import { useEffect, useState, type ReactNode } from 'react';
import { Eye, EyeOff } from 'lucide-react';
import { Button } from '@/components/ui/Button';
import { Dialog, DialogClose, DialogContent, DialogFooter, DialogHeader } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { Input } from '@/components/ui/Input';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { describeProbe, maskKey, type ProbeSummary } from '@/lib/format';
import {
  PROTOCOLS,
  PROTOCOL_HEADER_HINT,
  protocolLabel,
  type Endpoint,
  type Protocol,
  type Quirks,
  type Vendor,
} from '@/lib/types';
import { errorMessage } from '@/state/queries';

const REASONING_STYLES: ReadonlyArray<{ value: string; label: string }> = [
  { value: '', label: '协议默认' },
  { value: 'none', label: '不支持推理参数' },
  { value: 'chat_effort', label: 'Chat：reasoning_effort' },
  { value: 'chat_thinking_object', label: 'Chat：thinking 对象' },
  { value: 'chat_enable_thinking', label: 'Chat：enable_thinking' },
  { value: 'chat_reasoning_object', label: 'Chat：reasoning 对象' },
  { value: 'messages_thinking', label: 'Messages：thinking 对象' },
  { value: 'responses_reasoning', label: 'Responses：reasoning 对象' },
];

function secondsFromMs(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return '';
  return String(ms / 1000);
}

function parseSeconds(value: string): number | null {
  const trimmed = value.trim();
  if (trimmed === '') return null;
  const seconds = Number(trimmed);
  if (!Number.isFinite(seconds)) return null;
  return Math.round(seconds * 1000);
}

export interface VendorFormDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 要编辑的厂商；自定义新建时传 `emptyVendor()`。 */
  vendor: Vendor;
  /** 是否为编辑已有厂商（决定标题）。 */
  editing: boolean;
  /** 保存成功后回调。 */
  onSaved: (vendor: Vendor) => void;
}

/** 新增（自定义）或编辑厂商的表单对话框。 */
export function VendorFormDialog({ open, onOpenChange, vendor, editing, onSaved }: VendorFormDialogProps) {
  const [name, setName] = useState(vendor.name);
  const [apiKey, setApiKey] = useState(vendor.api_key);
  const [showKey, setShowKey] = useState(false);
  const [endpoints, setEndpoints] = useState<Record<Protocol, string>>(() => {
    const map: Record<Protocol, string> = { chat_completions: '', responses: '', messages: '' };
    for (const endpoint of vendor.endpoints) map[endpoint.protocol] = endpoint.base_url;
    return map;
  });
  const [proxyMode, setProxyMode] = useState(vendor.proxy.mode);
  const [proxyUrl, setProxyUrl] = useState(vendor.proxy.mode === 'custom' ? vendor.proxy.url : '');
  const [firstSec, setFirstSec] = useState(secondsFromMs(vendor.timeouts.first_byte_ms));
  const [idleSec, setIdleSec] = useState(secondsFromMs(vendor.timeouts.idle_ms));
  const [totalSec, setTotalSec] = useState(secondsFromMs(vendor.timeouts.total_ms));
  const [quirks, setQuirks] = useState<Quirks>(vendor.quirks);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<ProbeSummary | null>(null);

  // 每次打开时重置为传入的草稿。
  useEffect(() => {
    if (!open) return;
    setName(vendor.name);
    setApiKey(vendor.api_key);
    setShowKey(false);
    const map: Record<Protocol, string> = { chat_completions: '', responses: '', messages: '' };
    for (const endpoint of vendor.endpoints) map[endpoint.protocol] = endpoint.base_url;
    setEndpoints(map);
    setProxyMode(vendor.proxy.mode);
    setProxyUrl(vendor.proxy.mode === 'custom' ? vendor.proxy.url : '');
    setFirstSec(secondsFromMs(vendor.timeouts.first_byte_ms));
    setIdleSec(secondsFromMs(vendor.timeouts.idle_ms));
    setTotalSec(secondsFromMs(vendor.timeouts.total_ms));
    setQuirks(vendor.quirks);
    setError(null);
    setTestResult(null);
    setBusy(false);
    setTesting(false);
  }, [open, vendor]);

  const buildDraft = (): Vendor | null => {
    const trimmedName = name.trim();
    if (!trimmedName) {
      setError(t('vendors.nameRequired'));
      return null;
    }
    const endpointList: Endpoint[] = PROTOCOLS.filter((protocol) => endpoints[protocol].trim() !== '').map(
      (protocol) => ({ protocol, base_url: endpoints[protocol].trim() }),
    );
    if (endpointList.length === 0) {
      setError(t('vendors.endpointRequired'));
      return null;
    }
    const firstMs = parseSeconds(firstSec);
    const idleMs = parseSeconds(idleSec);
    if (firstMs === null || firstMs <= 0 || idleMs === null || idleMs <= 0) {
      setError('超时时间必须大于 0');
      return null;
    }
    let totalMs: number | null = null;
    if (totalSec.trim() !== '') {
      const parsed = parseSeconds(totalSec);
      if (parsed === null || parsed <= 0) {
        setError('总超时必须大于 0，或留空表示不限制');
        return null;
      }
      totalMs = parsed;
    }
    const proxy =
      proxyMode === 'custom'
        ? { mode: 'custom' as const, url: proxyUrl.trim() }
        : proxyMode === 'direct'
          ? { mode: 'direct' as const }
          : { mode: 'system' as const };
    return {
      ...vendor,
      name: trimmedName,
      api_key: apiKey.trim(),
      endpoints: endpointList,
      proxy,
      timeouts: { first_byte_ms: firstMs, idle_ms: idleMs, total_ms: totalMs },
      quirks: {
        ...quirks,
        reasoning_style: quirks.reasoning_style ? quirks.reasoning_style : null,
        models_path: quirks.models_path && quirks.models_path.trim() !== '' ? quirks.models_path.trim() : null,
      },
    };
  };

  const handleSave = async () => {
    setError(null);
    const draft = buildDraft();
    if (!draft) return;
    setBusy(true);
    try {
      const saved = await api.saveVendor(draft);
      onSaved(saved);
      onOpenChange(false);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const handleTest = async () => {
    setError(null);
    setTestResult(null);
    const draft = buildDraft();
    if (!draft) return;
    setTesting(true);
    try {
      const outcome = await api.testVendorConnection(draft);
      setTestResult(describeProbe(outcome));
    } catch (err) {
      setTestResult({ tone: 'danger', text: errorMessage(err) });
    } finally {
      setTesting(false);
    }
  };

  const checkbox = (label: string, checked: boolean, onChange: (checked: boolean) => void): ReactNode => (
    <label className="flex items-center gap-2 text-sm text-label">
      <input
        type="checkbox"
        className="size-4 rounded-[4px] accent-[var(--ar-accent)]"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      />
      {label}
    </label>
  );

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="w-[min(94vw,700px)]">
        <DialogHeader
          title={editing ? t('vendors.editTitle') : t('vendors.customTitle')}
          description={
            editing
              ? `正在编辑「${vendor.name}」；修改地址或密钥后会自动重新拉取模型列表。`
              : '为 Chat Completions、Responses、Messages 中的一种或多种填写接口地址。'
          }
        />
        <div className="space-y-5">
          <section className="space-y-3">
            <h3 className="text-xs font-semibold text-label-2">基础信息</h3>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <Field htmlFor="vendor-name" label={t('vendors.name')} required>
                <Input
                  id="vendor-name"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder="例如：我的智谱账号"
                />
              </Field>
              <Field
                htmlFor="vendor-key"
                label={t('vendors.apiKey')}
                hint={editing ? `当前密钥：${maskKey(vendor.api_key)}` : undefined}
                trailing={
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label={showKey ? t('vendors.hideKey') : t('vendors.showKey')}
                    onClick={() => setShowKey((value) => !value)}
                  >
                    {showKey ? <EyeOff aria-hidden /> : <Eye aria-hidden />}
                    {showKey ? t('vendors.hideKey') : t('vendors.showKey')}
                  </Button>
                }
              >
                <Input
                  id="vendor-key"
                  type={showKey ? 'text' : 'password'}
                  value={apiKey}
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => setApiKey(event.target.value)}
                  placeholder="粘贴厂商提供的 API Key"
                />
              </Field>
            </div>

            <Notice tone="info" data-testid="plaintext-notice">
              {t('vendors.plaintextNotice')}
            </Notice>
          </section>

          <fieldset className="space-y-2.5 border-t border-separator pt-4">
            <legend className="text-sm font-semibold text-label">{t('vendors.endpoints')}</legend>
            <p className="text-xs leading-relaxed text-label-2">{t('vendors.endpointsHint')}</p>
            <div className="space-y-2">
              {PROTOCOLS.map((protocol) => (
                <div
                  key={protocol}
                  className="grid grid-cols-1 gap-1.5 sm:grid-cols-[170px_minmax(0,1fr)] sm:items-center sm:gap-3"
                >
                  <label htmlFor={`endpoint-${protocol}`} className="text-sm leading-tight text-label">
                    <span className="block">{protocolLabel(protocol)}</span>
                    <span className="mt-0.5 block font-mono text-xs text-label-2">
                      {PROTOCOL_HEADER_HINT[protocol]}
                    </span>
                  </label>
                  <Input
                    id={`endpoint-${protocol}`}
                    aria-label={`${protocolLabel(protocol)} 地址`}
                    value={endpoints[protocol]}
                    spellCheck={false}
                    onChange={(event) =>
                      setEndpoints((current) => ({ ...current, [protocol]: event.target.value }))
                    }
                    placeholder={t('vendors.notConfigured')}
                  />
                </div>
              ))}
            </div>
          </fieldset>

          <section className="space-y-3 border-t border-separator pt-4">
            <h3 className="text-sm font-semibold text-label">代理与超时</h3>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <Field htmlFor="vendor-proxy-mode" label={t('vendors.proxy')}>
                <NativeSelect
                  id="vendor-proxy-mode"
                  value={proxyMode}
                  onChange={(event) => setProxyMode(event.target.value as Vendor['proxy']['mode'])}
                >
                  <option value="system">{t('vendors.proxySystem')}</option>
                  <option value="direct">{t('vendors.proxyDirect')}</option>
                  <option value="custom">{t('vendors.proxyCustom')}</option>
                </NativeSelect>
              </Field>
              {proxyMode === 'custom' ? (
                <Field htmlFor="vendor-proxy-url" label="代理地址">
                  <Input
                    id="vendor-proxy-url"
                    value={proxyUrl}
                    spellCheck={false}
                    onChange={(event) => setProxyUrl(event.target.value)}
                    placeholder={t('vendors.proxyPlaceholder')}
                  />
                </Field>
              ) : (
                <div className="hidden sm:block" />
              )}
            </div>

            <div>
              <p className="mb-1.5 text-xs font-medium text-label-2">{t('vendors.timeouts')}</p>
              <div className="grid grid-cols-3 gap-3">
                <Field htmlFor="vendor-first-byte" label={t('vendors.firstByte')}>
                  <Input
                    id="vendor-first-byte"
                    type="number"
                    min={1}
                    value={firstSec}
                    onChange={(event) => setFirstSec(event.target.value)}
                  />
                </Field>
                <Field htmlFor="vendor-idle" label={t('vendors.idle')}>
                  <Input
                    id="vendor-idle"
                    type="number"
                    min={1}
                    value={idleSec}
                    onChange={(event) => setIdleSec(event.target.value)}
                  />
                </Field>
                <Field htmlFor="vendor-total" label={t('vendors.total')} hint={t('vendors.totalHint')}>
                  <Input
                    id="vendor-total"
                    type="number"
                    min={1}
                    value={totalSec}
                    onChange={(event) => setTotalSec(event.target.value)}
                  />
                </Field>
              </div>
            </div>
          </section>

          <details className="rounded-[10px] border border-separator bg-fill/40 px-3 py-2.5 open:pb-3">
            <summary className="cursor-pointer select-none text-sm font-medium text-label outline-none focus-visible:ring-[3px] focus-visible:ring-accent/35">
              {t('vendors.quirks')}
            </summary>
            <div className="mt-3 space-y-3">
              <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                {checkbox(t('vendors.quirksBearer'), quirks.bearer_auth, (checked) =>
                  setQuirks((current) => ({ ...current, bearer_auth: checked })),
                )}
                {checkbox(t('vendors.quirksDeveloper'), quirks.developer_role, (checked) =>
                  setQuirks((current) => ({ ...current, developer_role: checked })),
                )}
                {checkbox(t('vendors.quirksStreamOptions'), quirks.stream_options, (checked) =>
                  setQuirks((current) => ({ ...current, stream_options: checked })),
                )}
                {checkbox(t('vendors.quirksEchoReasoning'), quirks.echo_reasoning_content, (checked) =>
                  setQuirks((current) => ({ ...current, echo_reasoning_content: checked })),
                )}
              </div>
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <Field htmlFor="vendor-reasoning-style" label={t('vendors.quirksReasoning')}>
                  <NativeSelect
                    id="vendor-reasoning-style"
                    value={quirks.reasoning_style ?? ''}
                    onChange={(event) =>
                      setQuirks((current) => ({
                        ...current,
                        reasoning_style: event.target.value === '' ? null : event.target.value,
                      }))
                    }
                  >
                    {REASONING_STYLES.map((style) => (
                      <option key={style.value} value={style.value}>
                        {style.label}
                      </option>
                    ))}
                  </NativeSelect>
                </Field>
                <Field htmlFor="vendor-models-path" label={t('vendors.quirksModelsPath')}>
                  <Input
                    id="vendor-models-path"
                    value={quirks.models_path ?? ''}
                    spellCheck={false}
                    onChange={(event) =>
                      setQuirks((current) => ({ ...current, models_path: event.target.value }))
                    }
                    placeholder="/models"
                  />
                </Field>
              </div>
            </div>
          </details>

          {testResult ? (
            <Notice tone={testResult.tone} role="status">
              {testResult.text}
            </Notice>
          ) : null}
          {error ? (
            <Notice tone="danger" role="alert">
              {error}
            </Notice>
          ) : null}
        </div>
        <DialogFooter className="justify-between">
          <Button variant="secondary" loading={testing} onClick={() => void handleTest()}>
            {testing ? t('common.testing') : t('vendors.test')}
          </Button>
          <div className="flex items-center gap-2">
            <DialogClose asChild>
              <Button variant="ghost" disabled={busy}>
                {t('common.cancel')}
              </Button>
            </DialogClose>
            <Button variant="primary" loading={busy} onClick={() => void handleSave()}>
              {t('common.save')}
            </Button>
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
