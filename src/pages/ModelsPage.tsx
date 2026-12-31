import { useEffect, useMemo, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Cpu, Plus, SlidersHorizontal, Trash2, Waypoints } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { Button } from '@/components/ui/Button';
import { Badge, Card, SectionTitle } from '@/components/ui/Card';
import { ConfirmDialog, Dialog, DialogClose, DialogContent, DialogFooter, DialogHeader } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { Input } from '@/components/ui/Input';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
import { Segmented } from '@/components/ui/Segmented';
import { Tip } from '@/components/ui/Tooltip';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { cn } from '@/lib/cn';
import { formatTokens, formatTps } from '@/lib/format';
import {
  PROTOCOLS,
  emptyOverride,
  protocolLabel,
  type ModelOverride,
  type ModelSpeedView,
  type ModelView,
  type Protocol,
  type UpstreamIdProbe,
  type Vendor,
} from '@/lib/types';
import {
  KEYS,
  errorMessage,
  useModelSpeedsQuery,
  useModelsQuery,
  useVendorsQuery,
} from '@/state/queries';

const EMPTY_MODELS: ModelView[] = [];
const EMPTY_VENDORS: Vendor[] = [];
const EMPTY_SPEEDS: ModelSpeedView[] = [];

type KindFilter = 'all' | 'chat' | 'other';
type TriState = 'inherit' | 'yes' | 'no';

function triValue(value: boolean | null): string {
  if (value === null) return t('models.capsUnknown');
  return value ? t('models.capYes') : t('models.capNo');
}

function triFromSelect(value: string): boolean | null {
  if (value === 'yes') return true;
  if (value === 'no') return false;
  return null;
}

function triToSelect(value: string): TriState {
  if (value === 'yes') return 'yes';
  if (value === 'no') return 'no';
  return 'inherit';
}

function CapsCell({ model }: { model: ModelView }) {
  const items: Array<{ label: string; value: boolean | null }> = [
    { label: t('models.capTool'), value: model.tool_call },
    { label: t('models.capVision'), value: model.vision },
    { label: t('models.capReasoning'), value: model.reasoning },
  ];
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs lg:flex-col lg:items-start lg:gap-y-1">
      {items.map((item) => (
        <span key={item.label} className={item.value === true ? 'text-success' : 'text-label-2'}>
          {item.label}：{triValue(item.value)}
        </span>
      ))}
    </div>
  );
}

export function ModelsPage() {
  const queryClient = useQueryClient();
  const modelsQuery = useModelsQuery();
  const vendorsQuery = useVendorsQuery();
  const speedsQuery = useModelSpeedsQuery();
  const models = modelsQuery.data ?? EMPTY_MODELS;
  const vendors = vendorsQuery.data ?? EMPTY_VENDORS;
  const speeds = speedsQuery.data ?? EMPTY_SPEEDS;
  const speedByModel = useMemo(
    () => new Map(speeds.map((item) => [`${item.vendor_id}/${item.model_id}`, item])),
    [speeds],
  );

  const [vendorFilter, setVendorFilter] = useState('all');
  const [kindFilter, setKindFilter] = useState<KindFilter>('all');
  const [manualOpen, setManualOpen] = useState(false);
  const [editTarget, setEditTarget] = useState<ModelView | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ModelView | null>(null);
  const [probeTarget, setProbeTarget] = useState<ModelView | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const rows = useMemo(
    () =>
      models.filter((model) => {
        // 模型页只显示在厂商编辑页勾选启用的模型。
        if (model.hidden) return false;
        if (vendorFilter !== 'all' && model.vendor_id !== vendorFilter) return false;
        if (kindFilter === 'chat' && !model.is_chat) return false;
        if (kindFilter === 'other' && model.is_chat) return false;
        return true;
      }),
    [models, vendorFilter, kindFilter],
  );

  const refreshModels = () => {
    void queryClient.invalidateQueries({ queryKey: KEYS.models });
    void queryClient.invalidateQueries({ queryKey: KEYS.routes });
    void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setDeleting(true);
    setError(null);
    try {
      await api.removeModel(deleteTarget.vendor_id, deleteTarget.model_id);
      setDeleteTarget(null);
      refreshModels();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setDeleting(false);
    }
  };

  const kindOptions: Array<{ value: KindFilter; label: string }> = [
    { value: 'all', label: t('models.kindAll') },
    { value: 'chat', label: t('models.kindChat') },
    { value: 'other', label: t('models.kindOther') },
  ];

  return (
    <div>
      <PageHeader
        subtitle={t('models.subtitle')}
        actions={
          <Button variant="primary" onClick={() => setManualOpen(true)}>
            <Plus aria-hidden />
            {t('models.addManual')}
          </Button>
        }
      />

      {error ? (
        <Notice tone="danger" role="alert" className="mb-4">
          {error}
        </Notice>
      ) : null}

      <div className="mb-4 flex flex-wrap items-end gap-3">
        <div className="w-44">
          <Field htmlFor="models-vendor-filter" label={t('models.filterVendor')}>
            <NativeSelect
              id="models-vendor-filter"
              value={vendorFilter}
              onChange={(event) => setVendorFilter(event.target.value)}
            >
              <option value="all">{t('common.all')}</option>
              {vendors.map((vendor) => (
                <option key={vendor.id} value={vendor.id}>
                  {vendor.name}
                </option>
              ))}
            </NativeSelect>
          </Field>
        </div>
        <Segmented
          ariaLabel={t('models.filterKind')}
          value={kindFilter}
          onChange={setKindFilter}
          options={kindOptions}
        />
        <span className="ml-auto pb-1 text-xs tabular-nums text-label-2">
          {t('models.count', { count: rows.length })}
        </span>
      </div>

      {modelsQuery.isLoading ? (
        <p className="text-sm text-label-2">{t('common.loading')}</p>
      ) : rows.length === 0 ? (
        <Card className="flex flex-col items-center justify-center px-6 py-12 text-center">
          <div className="flex size-12 items-center justify-center rounded-full bg-fill">
            <Cpu className="size-6 text-label-3" aria-hidden />
          </div>
          <p className="mt-3 text-sm text-label-2">{t('models.empty')}</p>
        </Card>
      ) : (
        <Card padded={false} className="overflow-hidden">
          <div className="hidden border-b border-separator bg-fill px-3 py-2 text-xs font-medium text-label-2 lg:grid lg:grid-cols-[minmax(0,1.2fr)_52px_68px_68px_140px_minmax(0,1fr)_84px] lg:gap-x-3">
            <span>{t('models.columnModel')}</span>
            <span>{t('models.columnKind')}</span>
            <span>{t('models.columnContext')}</span>
            <span>{t('models.columnMaxOutput')}</span>
            <span>{t('models.columnSpeed')}</span>
            <span>{t('models.columnCaps')}</span>
            <span className="text-right">{t('common.actions')}</span>
          </div>
          <div className="divide-y divide-separator">
            {rows.map((model) => {
              const speed = speedByModel.get(`${model.vendor_id}/${model.model_id}`);
              return (
              <div
                key={`${model.vendor_id}/${model.model_id}`}
                data-testid={`model-row-${model.vendor_id}-${model.model_id}`}
                className={cn(
                  'grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-3 gap-y-2 px-3 py-3 transition-colors duration-150 hover:bg-fill/40',
                  'lg:grid-cols-[minmax(0,1.2fr)_52px_68px_68px_140px_minmax(0,1fr)_84px] lg:gap-y-0',
                )}
              >
                <div className="min-w-0 lg:col-start-1 lg:row-start-1">
                  <div className="break-words font-mono text-xs font-medium text-label">{model.model_id}</div>
                  <div className="mt-1 flex flex-wrap items-center gap-1 text-xs text-label-2">
                    <span>{model.vendor_name}</span>
                    {model.manual ? <Badge tone="info">{t('models.manual')}</Badge> : null}
                  </div>
                </div>

                <div className="col-start-2 row-start-1 flex items-center justify-end gap-0.5 lg:col-start-7 lg:row-start-1">
                  <Tip content={t('models.upstreamIdAction')}>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-7"
                      aria-label={`${t('models.upstreamIdAction')} ${model.model_id}（${model.vendor_name}）`}
                      onClick={() => setProbeTarget(model)}
                    >
                      <Waypoints aria-hidden />
                    </Button>
                  </Tip>
                  <Tip content={t('models.editCaps')}>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-7"
                      aria-label={`${t('models.editCaps')} ${model.model_id}（${model.vendor_name}）`}
                      onClick={() => setEditTarget(model)}
                    >
                      <SlidersHorizontal aria-hidden />
                    </Button>
                  </Tip>
                  <Tip content={t('common.delete')}>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-7 text-danger hover:bg-danger-soft"
                      aria-label={`${t('common.delete')} ${model.model_id}（${model.vendor_name}）`}
                      onClick={() => setDeleteTarget(model)}
                    >
                      <Trash2 aria-hidden />
                    </Button>
                  </Tip>
                </div>

                <div className="col-span-2 flex flex-wrap items-center gap-x-4 gap-y-1.5 text-xs lg:contents">
                  <div className="lg:col-start-2 lg:row-start-1 lg:pt-0.5">
                    <Badge tone={model.is_chat ? 'success' : 'neutral'}>
                      {model.is_chat ? t('models.chat') : t('models.other')}
                    </Badge>
                  </div>
                  <div
                    className="lg:col-start-3 lg:row-start-1 lg:pt-0.5"
                    title={model.context_window ? String(model.context_window) : undefined}
                  >
                    <span className="text-label-2 lg:hidden">上下文 </span>
                    <span className="tabular-nums text-label">{formatTokens(model.context_window)}</span>
                  </div>
                  <div
                    className="lg:col-start-4 lg:row-start-1 lg:pt-0.5"
                    title={model.max_output_tokens ? String(model.max_output_tokens) : undefined}
                  >
                    <span className="text-label-2 lg:hidden">最大输出 </span>
                    <span className="tabular-nums text-label">{formatTokens(model.max_output_tokens)}</span>
                  </div>
                  <div
                    className="flex flex-wrap items-center gap-x-2 gap-y-0.5 lg:col-start-5 lg:row-start-1 lg:flex-col lg:items-start lg:gap-y-0.5"
                    data-testid={`model-speed-${model.vendor_id}-${model.model_id}`}
                    title={t('models.speedHint')}
                  >
                    <span className="text-label-2 lg:hidden">{t('models.columnSpeed')}：</span>
                    <span className="tabular-nums text-label">
                      {t('models.currentSpeed')} {formatTps(speed?.current_tps)}
                    </span>
                  </div>
                  <div className="min-w-0 lg:col-start-6 lg:row-start-1">
                    <CapsCell model={model} />
                  </div>
                </div>
              </div>
              );
            })}
          </div>
        </Card>
      )}

      <ManualAddDialog
        open={manualOpen}
        onOpenChange={setManualOpen}
        vendors={vendors}
        onAdded={() => {
          setManualOpen(false);
          refreshModels();
        }}
      />

      {probeTarget ? (
        <UpstreamIdDialog
          key={`${probeTarget.vendor_id}/${probeTarget.model_id}`}
          model={probeTarget}
          protocols={(vendors.find((vendor) => vendor.id === probeTarget.vendor_id)?.endpoints ?? []).map(
            (endpoint) => endpoint.protocol,
          )}
          onClose={() => setProbeTarget(null)}
        />
      ) : null}

      {editTarget ? (
        <CapabilityDialog
          key={`${editTarget.vendor_id}/${editTarget.model_id}`}
          model={editTarget}
          onClose={() => setEditTarget(null)}
          onSaved={() => {
            setEditTarget(null);
            refreshModels();
          }}
        />
      ) : null}

      <ConfirmDialog
        open={deleteTarget !== null}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title={t('models.deleteTitle')}
        description={
          deleteTarget
            ? t('models.deleteDesc', { vendor: deleteTarget.vendor_name, model: deleteTarget.model_id })
            : undefined
        }
        confirmText={t('common.delete')}
        destructive
        busy={deleting}
        onConfirm={() => void confirmDelete()}
      />
    </div>
  );
}

interface ManualAddDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  vendors: Array<{ id: string; name: string }>;
  onAdded: () => void;
}

function ManualAddDialog({ open, onOpenChange, vendors, onAdded }: ManualAddDialogProps) {
  const [vendorId, setVendorId] = useState(vendors[0]?.id ?? '');
  const [modelId, setModelId] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setVendorId(vendors[0]?.id ?? '');
    setModelId('');
    setError(null);
    setBusy(false);
  }, [open, vendors]);

  const save = async () => {
    if (!vendorId) {
      setError('请先选择厂商');
      return;
    }
    if (!modelId.trim()) {
      setError(t('models.modelIdRequired'));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.addManualModel(vendorId, modelId.trim());
      onAdded();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader title={t('models.addManual')} description={t('models.addManualDesc')} />
        <div className="space-y-4">
          {vendors.length === 0 ? (
            <Notice tone="warning">还没有厂商，请先到「厂商」页添加厂商。</Notice>
          ) : null}
          <Field htmlFor="manual-vendor" label={t('models.vendor')} required>
            <NativeSelect
              id="manual-vendor"
              value={vendorId}
              onChange={(event) => setVendorId(event.target.value)}
              disabled={vendors.length === 0}
            >
              {vendors.map((vendor) => (
                <option key={vendor.id} value={vendor.id}>
                  {vendor.name}
                </option>
              ))}
            </NativeSelect>
          </Field>
          <Field htmlFor="manual-model" label={t('models.modelId')} required>
            <Input
              id="manual-model"
              value={modelId}
              spellCheck={false}
              placeholder="例如：my-model"
              onChange={(event) => setModelId(event.target.value)}
            />
          </Field>
          {error ? (
            <Notice tone="danger" role="alert">
              {error}
            </Notice>
          ) : null}
        </div>
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost" disabled={busy}>
              {t('common.cancel')}
            </Button>
          </DialogClose>
          <Button variant="primary" loading={busy} onClick={() => void save()}>
            {t('common.save')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

interface CapabilityDialogProps {
  model: ModelView;
  onClose: () => void;
  onSaved: () => void;
}

function CapabilityDialog({ model, onClose, onSaved }: CapabilityDialogProps) {
  const [contextWindow, setContextWindow] = useState('');
  const [maxOutput, setMaxOutput] = useState('');
  const [toolCall, setToolCall] = useState<TriState>('inherit');
  const [vision, setVision] = useState<TriState>('inherit');
  const [reasoning, setReasoning] = useState<TriState>('inherit');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const parseOptionalNumber = (raw: string): { ok: true; value: number | null } | { ok: false } => {
    const trimmed = raw.trim();
    if (trimmed === '') return { ok: true, value: null };
    const value = Number(trimmed);
    if (!Number.isInteger(value) || value <= 0) return { ok: false };
    return { ok: true, value };
  };

  const save = async () => {
    const ctx = parseOptionalNumber(contextWindow);
    const max = parseOptionalNumber(maxOutput);
    if (!ctx.ok || !max.ok) {
      setError('上下文窗口与最大输出请填写正整数，或留空沿用内置资料');
      return;
    }
    setError(null);
    const value: ModelOverride = {
      ...emptyOverride(),
      hidden: model.hidden,
      context_window: ctx.value,
      max_output_tokens: max.value,
      tool_call: triFromSelect(toolCall),
      vision: triFromSelect(vision),
      reasoning: triFromSelect(reasoning),
    };
    setBusy(true);
    try {
      await api.setModelOverride(model.vendor_id, model.model_id, value);
      onSaved();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const triOptions: Array<{ value: TriState; label: string }> = [
    { value: 'inherit', label: t('models.capInherit') },
    { value: 'yes', label: t('models.capYes') },
    { value: 'no', label: t('models.capNo') },
  ];

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent>
        <DialogHeader
          title={`${t('models.editCaps')} · ${model.model_id}`}
          description={`${model.vendor_name} · ${t('models.editCapsDesc')}`}
        />
        <div className="space-y-4">
          <section className="space-y-2.5">
            <SectionTitle as="h3">上下文与输出</SectionTitle>
            <div className="grid grid-cols-2 gap-3">
              <Field
                htmlFor="cap-context"
                label={t('models.columnContext')}
                hint={`${t('models.capCurrent', { value: formatTokens(model.context_window) })}`}
              >
                <Input
                  id="cap-context"
                  type="number"
                  min={1}
                  value={contextWindow}
                  placeholder={model.context_window ? String(model.context_window) : '未知'}
                  onChange={(event) => setContextWindow(event.target.value)}
                />
              </Field>
              <Field
                htmlFor="cap-max-output"
                label={t('models.columnMaxOutput')}
                hint={`${t('models.capCurrent', { value: formatTokens(model.max_output_tokens) })}`}
              >
                <Input
                  id="cap-max-output"
                  type="number"
                  min={1}
                  value={maxOutput}
                  placeholder={model.max_output_tokens ? String(model.max_output_tokens) : '未知'}
                  onChange={(event) => setMaxOutput(event.target.value)}
                />
              </Field>
            </div>
          </section>
          <section className="space-y-2.5 border-t border-separator pt-4">
            <SectionTitle as="h3">能力覆盖</SectionTitle>
            <div className="grid grid-cols-3 gap-3">
              <Field
                htmlFor="cap-tool"
                label={t('models.capTool')}
                hint={t('models.capCurrent', { value: triValue(model.tool_call) })}
              >
                <NativeSelect
                  id="cap-tool"
                  value={toolCall}
                  onChange={(event) => setToolCall(triToSelect(event.target.value))}
                >
                  {triOptions.map((option) => (
                    <option key={option.value} value={option.value}>
                      {option.label}
                    </option>
                  ))}
                </NativeSelect>
              </Field>
              <Field
                htmlFor="cap-vision"
                label={t('models.capVision')}
                hint={t('models.capCurrent', { value: triValue(model.vision) })}
              >
                <NativeSelect
                  id="cap-vision"
                  value={vision}
                  onChange={(event) => setVision(triToSelect(event.target.value))}
                >
                  {triOptions.map((option) => (
                    <option key={option.value} value={option.value}>
                      {option.label}
                    </option>
                  ))}
                </NativeSelect>
              </Field>
              <Field
                htmlFor="cap-reasoning"
                label={t('models.capReasoning')}
                hint={t('models.capCurrent', { value: triValue(model.reasoning) })}
              >
                <NativeSelect
                  id="cap-reasoning"
                  value={reasoning}
                  onChange={(event) => setReasoning(triToSelect(event.target.value))}
                >
                  {triOptions.map((option) => (
                    <option key={option.value} value={option.value}>
                      {option.label}
                    </option>
                  ))}
                </NativeSelect>
              </Field>
            </div>
          </section>
          {error ? (
            <Notice tone="danger" role="alert">
              {error}
            </Notice>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" disabled={busy} onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" loading={busy} onClick={() => void save()}>
            {t('common.save')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function UpstreamIdDialog({
  model,
  protocols,
  onClose,
}: {
  model: ModelView;
  protocols: Protocol[];
  onClose: () => void;
}) {
  const availableProtocols = protocols.length > 0 ? protocols : PROTOCOLS;
  const [protocol, setProtocol] = useState<Protocol>(availableProtocols[0]!);
  const [probe, setProbe] = useState<UpstreamIdProbe | null>(null);
  const [rule, setRule] = useState('');
  const [busy, setBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  const send = async (nextProtocol: Protocol = protocol) => {
    setBusy(true);
    setError(null);
    setSaved(false);
    try {
      const result = await api.probeUpstreamId(model.vendor_id, model.model_id, nextProtocol);
      setProbe(result);
      setRule(result.rule.join(', '));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  // 打开面板即默认发一次请求。
  useEffect(() => {
    void send(protocol);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const saveRule = async () => {
    setSaving(true);
    setError(null);
    setSaved(false);
    try {
      const paths = rule
        .split(/[\n,]+/)
        .map((item) => item.trim())
        .filter((item) => item !== '');
      await api.setRequestIdRule(model.vendor_id, protocol, paths);
      setSaved(true);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose(); }}>
      <DialogContent size="lg">
        <DialogHeader
          title={t('models.upstreamIdTitle', { model: model.model_id })}
          description={t('models.upstreamIdDesc', {
            vendor: model.vendor_name,
            protocol: protocolLabel(protocol),
          })}
        />
        <div className="space-y-4 text-xs" data-testid="upstream-id-dialog">
          <div className="flex flex-wrap items-end gap-2">
            <Field htmlFor="upstream-id-protocol" label="协议">
              <NativeSelect
                id="upstream-id-protocol"
                value={protocol}
                onChange={(event) => {
                  const next = event.target.value as Protocol;
                  setProtocol(next);
                  void send(next);
                }}
              >
                {availableProtocols.map((item) => (
                  <option key={item} value={item}>
                    {protocolLabel(item)}
                  </option>
                ))}
              </NativeSelect>
            </Field>
            <Button variant="secondary" size="sm" loading={busy} onClick={() => void send()}>
              {busy ? t('models.upstreamIdSending') : probe ? t('models.upstreamIdResend') : t('models.upstreamIdSend')}
            </Button>
          </div>

          {error ? (
            <Notice tone="danger" role="alert" className="select-text">
              {error}
            </Notice>
          ) : null}

          {probe ? (
            <>
              <section className="space-y-1.5 rounded-[8px] border border-separator bg-fill p-3">
                <p className="font-semibold text-label-2">
                  {t('models.upstreamIdRequest')} · {probe.method} {probe.url}
                </p>
                <div>
                  <p className="mb-1 text-label-2">{t('models.upstreamIdHeaders')}</p>
                  <pre className="max-h-40 overflow-auto rounded-[6px] bg-separator/40 p-2 font-mono text-[11px] leading-relaxed select-text whitespace-pre-wrap break-all">
                    {probe.request_headers.map(([name, value]) => `${name}: ${value}`).join('\n')}
                  </pre>
                </div>
                <div>
                  <p className="mb-1 text-label-2">{t('models.upstreamIdBody')}</p>
                  <pre
                    data-testid="upstream-id-request-body"
                    className="max-h-56 overflow-auto rounded-[6px] bg-separator/40 p-2 font-mono text-[11px] leading-relaxed select-text whitespace-pre-wrap break-all"
                  >
                    {probe.request_body}
                  </pre>
                </div>
              </section>

              <section className="space-y-1.5 rounded-[8px] border border-separator bg-fill p-3">
                <p className="font-semibold text-label-2">
                  {t('models.upstreamIdResponse')}
                  {probe.status > 0 ? ` · HTTP ${probe.status}` : ''}
                </p>
                {probe.error ? (
                  <Notice tone="danger" className="select-text">
                    {t('models.upstreamIdError')}：{probe.error}
                  </Notice>
                ) : null}
                <div>
                  <p className="mb-1 text-label-2">{t('models.upstreamIdResponseHeaders')}</p>
                  <pre className="max-h-48 overflow-auto rounded-[6px] bg-separator/40 p-2 font-mono text-[11px] leading-relaxed select-text whitespace-pre-wrap break-all">
                    {probe.response_headers.map(([name, value]) => `${name}: ${value}`).join('\n')}
                  </pre>
                </div>
                <div>
                  <p className="mb-1 text-label-2">
                    {t('models.upstreamIdResponseBody')}
                    {probe.response_body_truncated ? ` ${t('models.upstreamIdTruncated')}` : ''}
                  </p>
                  <pre
                    data-testid="upstream-id-response-body"
                    className="max-h-72 overflow-auto rounded-[6px] bg-separator/40 p-2 font-mono text-[11px] leading-relaxed select-text whitespace-pre-wrap break-all"
                  >
                    {probe.response_body || '—'}
                  </pre>
                </div>
              </section>

              <section className="space-y-1.5">
                <p className="font-semibold text-label-2">{t('models.upstreamIdDetected')}</p>
                {probe.detected_upstream_request_id ? (
                  <p className="flex flex-wrap items-center gap-1.5">
                    <span className="font-mono text-label select-text">{probe.detected_upstream_request_id}</span>
                    {probe.upstream_id_source ? (
                      <Badge tone="info">{probe.upstream_id_source}</Badge>
                    ) : null}
                  </p>
                ) : (
                  <p className="text-label-2">{t('models.upstreamIdDetectedNone')}</p>
                )}
                {probe.candidates.length > 0 ? (
                  <div>
                    <p className="mb-1 text-label-2">{t('models.upstreamIdCandidates')}</p>
                    <div className="flex flex-wrap gap-1.5">
                      {probe.candidates.map((candidate) => (
                        <button
                          key={candidate.source}
                          type="button"
                          className="rounded-[6px] border border-separator material-control px-2 py-1 font-mono text-[11px] text-label hover:border-separator-strong"
                          onClick={() => setRule(candidate.source)}
                        >
                          {candidate.source} = {candidate.value}
                        </button>
                      ))}
                    </div>
                  </div>
                ) : null}
              </section>
            </>
          ) : null}

          <section className="space-y-1.5 border-t border-separator pt-3">
            <Field htmlFor="upstream-id-rule" label={t('models.upstreamIdRule')} hint={t('models.upstreamIdRuleHint')}>
              <Input
                id="upstream-id-rule"
                value={rule}
                spellCheck={false}
                placeholder="header:x-request-id, body:$.id"
                onChange={(event) => {
                  setRule(event.target.value);
                  setSaved(false);
                }}
              />
            </Field>
            {saved ? (
              <p className="text-xs text-success" role="status">
                {t('models.upstreamIdSaved')}
              </p>
            ) : null}
          </section>
        </div>
        <DialogFooter>
          <Button variant="ghost" disabled={saving} onClick={onClose}>
            {t('common.close')}
          </Button>
          <Button variant="primary" loading={saving} onClick={() => void saveRule()}>
            {t('models.upstreamIdSave')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
