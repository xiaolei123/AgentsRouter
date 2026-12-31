import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Eye, EyeOff, RefreshCw } from 'lucide-react';
import { Button } from '@/components/ui/Button';
import { Dialog, DialogClose, DialogContent, DialogFooter, DialogHeader } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { Input } from '@/components/ui/Input';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Badge, SectionTitle } from '@/components/ui/Card';
import { Notice } from '@/components/ui/Notice';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { describeProbe, describeRefresh, maskKey, type ProbeSummary } from '@/lib/format';
import {
  PROTOCOLS,
  PROTOCOL_HEADER_HINT,
  protocolLabel,
  type Endpoint,
  type ModelView,
  type Protocol,
  type Quirks,
  type Vendor,
} from '@/lib/types';
import { KEYS, errorMessage, useModelsQuery } from '@/state/queries';

const EMPTY_MODELS: ModelView[] = [];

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
  const queryClient = useQueryClient();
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
  const [selectedModels, setSelectedModels] = useState<Set<string>>(new Set());
  const [modelsReady, setModelsReady] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshResult, setRefreshResult] = useState<ProbeSummary | null>(null);
  const seenModelsRef = useRef<Set<string>>(new Set());
  const modelsQuery = useModelsQuery();
  const allModels = modelsQuery.data ?? EMPTY_MODELS;
  const vendorModels = useMemo(
    () => (editing && vendor.id ? allModels.filter((model) => model.vendor_id === vendor.id) : []),
    [editing, vendor.id, allModels],
  );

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
    setSelectedModels(new Set());
    setModelsReady(false);
    setRefreshing(false);
    setRefreshResult(null);
    seenModelsRef.current = new Set();
  }, [open, vendor]);

  // 模型列表加载完成后，按当前可见状态初始化勾选集合（只初始化一次）。
  useEffect(() => {
    if (!open || !editing || modelsReady || modelsQuery.data === undefined) return;
    const visible = vendorModels.filter((model) => !model.hidden).map((model) => model.model_id);
    setSelectedModels(new Set(visible));
    seenModelsRef.current = new Set(vendorModels.map((model) => model.model_id));
    setModelsReady(true);
  }, [open, editing, modelsReady, modelsQuery.data, vendorModels]);

  // 刷新模型后新增的模型：按默认可见状态补进勾选集合，并清理已消失的模型。
  useEffect(() => {
    if (!open || !editing || !modelsReady) return;
    const known = seenModelsRef.current;
    const currentIds = new Set(vendorModels.map((model) => model.model_id));
    const newlyVisible: string[] = [];
    let changed = false;
    for (const model of vendorModels) {
      if (!known.has(model.model_id)) {
        known.add(model.model_id);
        changed = true;
        if (!model.hidden) newlyVisible.push(model.model_id);
      }
    }
    for (const id of [...known]) {
      if (!currentIds.has(id)) {
        known.delete(id);
        changed = true;
      }
    }
    if (!changed) return;
    setSelectedModels((previous) => {
      const next = new Set([...previous].filter((id) => currentIds.has(id)));
      for (const id of newlyVisible) next.add(id);
      return next;
    });
  }, [open, editing, modelsReady, vendorModels]);

  const handleRefreshModels = async () => {
    if (!vendor.id) return;
    setRefreshing(true);
    setRefreshResult(null);
    try {
      const outcome = await api.refreshVendorModels(vendor.id);
      setRefreshResult(describeRefresh(outcome));
      void queryClient.invalidateQueries({ queryKey: KEYS.models });
      void queryClient.invalidateQueries({ queryKey: KEYS.routes });
      void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
    } catch (err) {
      setRefreshResult({ tone: 'danger', text: errorMessage(err) });
    } finally {
      setRefreshing(false);
    }
  };

  const toggleModel = (modelId: string, checked: boolean) => {
    setSelectedModels((current) => {
      const next = new Set(current);
      if (checked) next.add(modelId);
      else next.delete(modelId);
      return next;
    });
  };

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
      // 编辑已有厂商且模型列表已加载时，一并保存勾选启用的模型。
      if (editing && vendor.id && modelsReady) {
        await api.setVendorEnabledModels(vendor.id, Array.from(selectedModels));
      }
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
      <DialogContent size="lg">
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
            <SectionTitle as="h3">基础信息</SectionTitle>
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
                  autoComplete="new-password"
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

          <fieldset className="space-y-3 border-t border-separator pt-4">
            <legend className="text-xs font-semibold text-label-2">{t('vendors.endpoints')}</legend>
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
            <SectionTitle as="h3">代理与超时</SectionTitle>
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

          <details className="rounded-[10px] border border-separator bg-fill px-3 py-2.5 open:pb-3">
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
              <div className="space-y-2" data-testid="vendor-request-id-rules">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-medium text-label">{t('vendors.requestIdRules')}</span>
                  {Object.keys(quirks.request_id_rules).length > 0 ? (
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => setQuirks((current) => ({ ...current, request_id_rules: {} }))}
                    >
                      {t('vendors.requestIdRulesReset')}
                    </Button>
                  ) : null}
                </div>
                {Object.keys(quirks.request_id_rules).length === 0 ? (
                  <p className="text-xs text-label-2">{t('vendors.requestIdRulesAuto')}</p>
                ) : (
                  <ul className="space-y-1 text-xs">
                    {Object.entries(quirks.request_id_rules).map(([protocol, paths]) => (
                      <li key={protocol} className="flex flex-wrap items-center gap-1.5">
                        <Badge tone="neutral">{protocolLabel(protocol as Protocol)}</Badge>
                        <span className="break-all font-mono text-label">{paths.join('、')}</span>
                      </li>
                    ))}
                  </ul>
                )}
                <p className="text-xs text-label-2">{t('vendors.requestIdRulesHint')}</p>
              </div>
            </div>
          </details>

          {editing ? (
            <section className="space-y-3 border-t border-separator pt-4" data-testid="vendor-models-section">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <SectionTitle as="h3" className="mb-0">
                  {t('vendors.enabledModels')}
                </SectionTitle>
                <div className="flex items-center gap-2">
                  {modelsReady && vendorModels.length > 0 ? (
                    <span className="text-xs tabular-nums text-label-2">
                      {t('vendors.enabledModelsCount', {
                        selected: selectedModels.size,
                        total: vendorModels.length,
                      })}
                    </span>
                  ) : null}
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    loading={refreshing}
                    onClick={() => void handleRefreshModels()}
                  >
                    <RefreshCw aria-hidden />
                    {refreshing ? t('vendors.refreshingModels') : t('vendors.refreshModels')}
                  </Button>
                </div>
              </div>
              <p className="text-xs leading-relaxed text-label-2">{t('vendors.enabledModelsHint')}</p>
              {refreshResult ? (
                <Notice tone={refreshResult.tone} role="status">
                  {refreshResult.text}
                </Notice>
              ) : null}
              {modelsQuery.isLoading || !modelsReady ? (
                <p className="text-xs text-label-2">{t('common.loading')}</p>
              ) : vendorModels.length === 0 ? (
                <Notice tone="info">{t('vendors.enabledModelsEmpty')}</Notice>
              ) : (
                <>
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      type="button"
                      variant="secondary"
                      size="sm"
                      onClick={() =>
                        setSelectedModels(new Set(vendorModels.map((model) => model.model_id)))
                      }
                    >
                      {t('vendors.selectAllModels')}
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => setSelectedModels(new Set())}
                    >
                      {t('vendors.clearAllModels')}
                    </Button>
                  </div>
                  <div
                    className="max-h-64 overflow-y-auto rounded-[10px] border border-separator bg-fill p-2"
                    data-testid="vendor-models-list"
                  >
                    <div
                      className="grid grid-cols-1 gap-1.5 sm:grid-cols-2 xl:grid-cols-3"
                      data-testid="vendor-models-grid"
                    >
                      {vendorModels.map((model) => {
                        const checked = selectedModels.has(model.model_id);
                        return (
                          <label
                            key={model.model_id}
                            title={model.model_id}
                            className="flex min-w-0 cursor-pointer items-center gap-2 rounded-[8px] border border-separator bg-panel px-2 py-1.5 text-xs text-label transition-colors duration-150 hover:bg-fill/60"
                          >
                            <input
                              type="checkbox"
                              className="size-4 shrink-0 rounded-[4px] accent-[var(--ar-accent)]"
                              checked={checked}
                              onChange={(event) =>
                                toggleModel(model.model_id, event.target.checked)
                              }
                              data-testid={`vendor-model-${model.model_id}`}
                            />
                            <span className="min-w-0 flex-1 truncate font-mono">
                              {model.model_id}
                            </span>
                            {!model.is_chat ? (
                              <Badge tone="neutral" className="shrink-0">
                                {t('models.other')}
                              </Badge>
                            ) : null}
                            {model.manual ? (
                              <Badge tone="info" className="shrink-0">
                                {t('models.manual')}
                              </Badge>
                            ) : null}
                          </label>
                        );
                      })}
                    </div>
                  </div>
                </>
              )}
            </section>
          ) : null}

          {testResult ? (
            <Notice tone={testResult.tone} role="status" className="select-text">
              {testResult.text}
            </Notice>
          ) : null}
          {error ? (
            <Notice tone="danger" role="alert" className="select-text">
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
