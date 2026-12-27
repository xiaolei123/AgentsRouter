import { type CSSProperties, type PointerEvent as ReactPointerEvent, useEffect, useMemo, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import {
  ArrowDown,
  ArrowUp,
  Building2,
  Eye,
  EyeOff,
  GripVertical,
  Plus,
  RefreshCw,
  Search,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { Button } from '@/components/ui/Button';
import { Badge, Card } from '@/components/ui/Card';
import { ConfirmDialog, Dialog, DialogClose, DialogContent, DialogFooter, DialogHeader } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { Input } from '@/components/ui/Input';
import { Notice } from '@/components/ui/Notice';
import { Switch } from '@/components/ui/Switch';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { cn } from '@/lib/cn';
import { describeProbe, describeRefresh, displayBaseUrl, maskKey, type ProbeSummary } from '@/lib/format';
import {
  FAILURE_CLASS_LABEL,
  HEALTH_STATE_LABEL,
  protocolLabel,
  type HealthIssue,
  type Preset,
  type Vendor,
} from '@/lib/types';
import {
  KEYS,
  errorMessage,
  useDiscoveryProgress,
  useHealthIssuesQuery,
  usePresetsQuery,
  useVendorsQuery,
} from '@/state/queries';
import { VendorFormDialog } from './vendors/VendorFormDialog';
import { emptyVendor } from '@/lib/types';

interface HealthBadge {
  tone: 'success' | 'warning' | 'danger';
  label: string;
  detail: string;
}

function healthBadges(issues: HealthIssue[], vendorId: string): HealthBadge[] {
  const own = issues.filter((issue) => issue.vendor_id === vendorId);
  if (own.length === 0) return [];
  return own.map((issue) => {
    const scope = [issue.protocol ? protocolLabel(issue.protocol) : null, issue.model]
      .filter(Boolean)
      .join(' / ');
    const state = HEALTH_STATE_LABEL[issue.state];
    const reason = issue.reason ? FAILURE_CLASS_LABEL[issue.reason] : null;
    const detail = [scope, reason, issue.message].filter(Boolean).join(' · ');
    return {
      tone: issue.state === 'breaker_open' ? 'danger' : 'warning',
      label: scope ? `${scope}：${state}` : state,
      detail: detail || state,
    };
  });
}

function proxyText(vendor: Vendor): string {
  if (vendor.proxy.mode === 'system') return t('vendors.proxySystem');
  if (vendor.proxy.mode === 'direct') return t('vendors.proxyDirect');
  return `自定义 ${vendor.proxy.url}`;
}

const AVATAR_TONES = [1, 2, 3, 5, 6, 7] as const;

function hashTone(name: string): number {
  let hash = 0;
  for (let index = 0; index < name.length; index += 1) {
    hash = (hash * 31 + name.charCodeAt(index)) >>> 0;
  }
  return AVATAR_TONES[hash % AVATAR_TONES.length] ?? 1;
}

/** 厂商字母头像：颜色由名称决定，不随渲染变化。 */
function VendorAvatar({ name }: { name: string }) {
  const tone = hashTone(name);
  const initial = Array.from(name.trim())[0] ?? '?';
  return (
    <span
      aria-hidden
      data-testid="vendor-avatar"
      className="flex size-9 shrink-0 items-center justify-center rounded-[9px] text-sm font-semibold text-label"
      style={{ background: `color-mix(in srgb, var(--ar-chart-${tone}) 18%, var(--ar-panel))` }}
    >
      {initial.toUpperCase()}
    </span>
  );
}


interface VendorDragRow {
  id: string;
  top: number;
  height: number;
}

interface VendorDragState {
  id: string;
  pointerId: number;
  startY: number;
  offset: number;
  startIndex: number;
  targetIndex: number;
  rows: VendorDragRow[];
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    Boolean(target.closest('button, a, input, select, textarea, label'))
  );
}

/** 计算拖动时各行的位置偏移：被拖动的行跟随指针，其余行让出 / 填补空位。 */
function previewOffsets(drag: VendorDragState): Map<string, number> {
  const heightById = new Map(drag.rows.map((row) => [row.id, row.height]));
  const originalTop = new Map(drag.rows.map((row) => [row.id, row.top]));
  const order = drag.rows.map((row) => row.id).filter((id) => id !== drag.id);
  order.splice(drag.targetIndex, 0, drag.id);
  let y = drag.rows[0]?.top ?? 0;
  const offsets = new Map<string, number>();
  for (const id of order) {
    const top = originalTop.get(id) ?? y;
    offsets.set(id, y - top);
    y += heightById.get(id) ?? 0;
  }
  return offsets;
}

export function VendorsPage() {
  const queryClient = useQueryClient();
  const vendorsQuery = useVendorsQuery();
  const presetsQuery = usePresetsQuery();
  const issuesQuery = useHealthIssuesQuery();
  const progress = useDiscoveryProgress();

  const vendors = vendorsQuery.data ?? [];
  const presets = presetsQuery.data ?? [];
  const issues = issuesQuery.data ?? [];

  const [addOpen, setAddOpen] = useState(false);
  const [formVendor, setFormVendor] = useState<{ vendor: Vendor; editing: boolean } | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<Vendor | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [drag, setDrag] = useState<VendorDragState | null>(null);
  const dragRef = useRef<VendorDragState | null>(null);

  const refreshAll = () => {
    void queryClient.invalidateQueries({ queryKey: KEYS.vendors });
    void queryClient.invalidateQueries({ queryKey: KEYS.health });
    void queryClient.invalidateQueries({ queryKey: KEYS.models });
    void queryClient.invalidateQueries({ queryKey: KEYS.routes });
    void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
  };

  const applyOrder = (ids: string[]) => {
    if (ids.length !== vendors.length) return;
    const byId = new Map(vendors.map((vendor) => [vendor.id, vendor]));
    const optimistic = ids.map((id) => byId.get(id)).filter((vendor): vendor is Vendor => Boolean(vendor));
    const previous = vendors;
    queryClient.setQueryData(KEYS.vendors, optimistic);
    setActionError(null);
    void api
      .reorderVendors(ids)
      .then(() => {
        void queryClient.invalidateQueries({ queryKey: KEYS.vendors });
        void queryClient.invalidateQueries({ queryKey: KEYS.routes });
        void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
      })
      .catch((error: unknown) => {
        queryClient.setQueryData(KEYS.vendors, previous);
        setActionError(errorMessage(error));
      });
  };

  const moveVendor = (id: string, delta: number) => {
    const ids = vendors.map((vendor) => vendor.id);
    const from = ids.indexOf(id);
    const to = from + delta;
    if (from < 0 || to < 0 || to >= ids.length) return;
    const [moved] = ids.splice(from, 1);
    if (moved === undefined) return;
    ids.splice(to, 0, moved);
    applyOrder(ids);
  };

  const updateDrag = (next: VendorDragState | null) => {
    dragRef.current = next;
    setDrag(next);
  };

  const startDrag = (event: ReactPointerEvent<HTMLLIElement>, id: string) => {
    if (event.button !== 0 || dragRef.current || isInteractiveTarget(event.target)) return;
    const list = event.currentTarget.parentElement;
    if (!list) return;
    const rows = Array.from(list.querySelectorAll<HTMLElement>('[data-vendor-row]'))
      .map((element) => {
        const rect = element.getBoundingClientRect();
        return { id: element.dataset.vendorId ?? '', top: rect.top, height: rect.height };
      })
      .filter((row) => row.id !== '');
    if (rows.length < 2 || rows.some((row) => row.height <= 0)) return;
    const startIndex = vendors.findIndex((vendor) => vendor.id === id);
    if (startIndex < 0) return;
    event.preventDefault();
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // 无法捕获指针时仍可依赖冒泡事件。
    }
    updateDrag({
      id,
      pointerId: event.pointerId,
      startY: event.clientY,
      offset: 0,
      startIndex,
      targetIndex: startIndex,
      rows,
    });
  };

  const moveDrag = (event: ReactPointerEvent<HTMLLIElement>) => {
    const current = dragRef.current;
    if (!current || current.pointerId !== event.pointerId) return;
    event.preventDefault();
    const offset = event.clientY - current.startY;
    const draggedRow = current.rows.find((row) => row.id === current.id);
    if (!draggedRow) return;
    const draggedCenter = draggedRow.top + draggedRow.height / 2 + offset;
    let targetIndex = 0;
    for (const row of current.rows) {
      if (row.id === current.id) continue;
      if (draggedCenter > row.top + row.height / 2) targetIndex += 1;
    }
    if (offset === current.offset && targetIndex === current.targetIndex) return;
    updateDrag({ ...current, offset, targetIndex });
  };

  const endDrag = (event: ReactPointerEvent<HTMLLIElement>, commit: boolean) => {
    const current = dragRef.current;
    if (!current || current.pointerId !== event.pointerId) return;
    try {
      if (event.currentTarget.hasPointerCapture?.(event.pointerId)) {
        event.currentTarget.releasePointerCapture(event.pointerId);
      }
    } catch {
      // 忽略指针捕获释放失败。
    }
    updateDrag(null);
    if (!commit || current.targetIndex === current.startIndex) return;
    const ids = vendors.map((vendor) => vendor.id);
    const from = ids.indexOf(current.id);
    if (from < 0) return;
    const [moved] = ids.splice(from, 1);
    if (moved === undefined) return;
    ids.splice(current.targetIndex, 0, moved);
    applyOrder(ids);
  };

  const dragOffsets = drag ? previewOffsets(drag) : null;

  const toggleEnabled = (vendor: Vendor, enabled: boolean) => {
    setActionError(null);
    void api
      .setVendorEnabled(vendor.id, enabled)
      .then(() => {
        refreshAll();
      })
      .catch((error: unknown) => setActionError(errorMessage(error)));
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setDeleting(true);
    setActionError(null);
    try {
      await api.deleteVendor(deleteTarget.id);
      setDeleteTarget(null);
      refreshAll();
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setDeleting(false);
    }
  };

  return (
    <div>
      <PageHeader
        subtitle={t('vendors.subtitle')}
        actions={
          <Button variant="primary" onClick={() => setAddOpen(true)}>
            <Plus aria-hidden />
            {t('vendors.add')}
          </Button>
        }
      />

      {actionError ? (
        <Notice tone="danger" role="alert" className="mb-4 select-text">
          {actionError}
        </Notice>
      ) : null}

      {vendorsQuery.isLoading ? (
        <p className="text-sm text-label-2">{t('common.loading')}</p>
      ) : vendors.length === 0 ? (
        <Card className="flex flex-col items-center justify-center px-6 py-12 text-center">
          <div className="flex size-12 items-center justify-center rounded-full bg-fill">
            <Building2 className="size-6 text-label-3" aria-hidden />
          </div>
          <p className="mt-3 text-sm text-label-2">{t('vendors.empty')}</p>
        </Card>
      ) : (
        <ul
          className="material-panel overflow-hidden rounded-panel border border-separator"
          aria-label="厂商列表"
        >
          {vendors.map((vendor, index) => {
            const badges = healthBadges(issues, vendor.id);
            const discovery = progress[vendor.id];
            const isDragging = drag?.id === vendor.id;
            const rowOffset = drag && !isDragging ? (dragOffsets?.get(vendor.id) ?? 0) : 0;
            const rowStyle: CSSProperties | undefined = drag
              ? isDragging
                ? { transform: `translateY(${drag.offset}px)`, zIndex: 20 }
                : {
                    transform: rowOffset ? `translateY(${rowOffset}px)` : undefined,
                    transition: 'transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1)',
                  }
              : undefined;
            return (
              <li
                key={vendor.id}
                data-testid={`vendor-card-${vendor.id}`}
                data-vendor-row=""
                data-vendor-id={vendor.id}
                onPointerDown={(event) => startDrag(event, vendor.id)}
                onPointerMove={moveDrag}
                onPointerUp={(event) => endDrag(event, true)}
                onPointerCancel={(event) => endDrag(event, false)}
                onLostPointerCapture={(event) => {
                  if (dragRef.current?.pointerId === event.pointerId) updateDrag(null);
                }}
                style={rowStyle}
                className={cn(
                  'border-b border-separator p-4 last:border-b-0',
                  isDragging
                    ? 'material-control relative z-20 cursor-grabbing rounded-panel border-transparent shadow-float'
                    : 'bg-transparent transition-[background-color,opacity] duration-150 ease-fluid hover:bg-fill/40',
                  drag && 'select-none',
                  !vendor.enabled && !isDragging && 'opacity-75',
                )}
              >
                <div className="flex items-start gap-3">
                  <div className="flex shrink-0 flex-col items-center gap-0.5 pt-0.5">
                    <GripVertical
                      className="size-4 cursor-grab text-label-3"
                      aria-hidden
                      data-testid={`vendor-drag-${vendor.id}`}
                    />
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-6"
                      aria-label={`上移 ${vendor.name}`}
                      disabled={index === 0}
                      onClick={() => moveVendor(vendor.id, -1)}
                    >
                      <ArrowUp className="size-3.5" aria-hidden />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-6"
                      aria-label={`下移 ${vendor.name}`}
                      disabled={index === vendors.length - 1}
                      onClick={() => moveVendor(vendor.id, 1)}
                    >
                      <ArrowDown className="size-3.5" aria-hidden />
                    </Button>
                  </div>

                  <VendorAvatar name={vendor.name} />

                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-sm font-semibold text-label">{vendor.name}</span>
                      <Badge tone={vendor.enabled ? 'success' : 'neutral'} dot>
                        {vendor.enabled ? t('common.enabled') : t('common.disabled')}
                      </Badge>
                      {badges.length === 0 ? (
                        <Badge tone="success" dot>
                          {t('vendors.healthy')}
                        </Badge>
                      ) : (
                        badges.map((badge, badgeIndex) => (
                          <span key={badgeIndex} title={badge.detail}>
                            <Badge tone={badge.tone} dot>
                              {badge.label}
                            </Badge>
                          </span>
                        ))
                      )}
                      {discovery?.phase === 'started' ? <Badge tone="info">正在拉取模型…</Badge> : null}
                    </div>

                    <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-label-2">
                      <span>
                        {t('vendors.keyMasked')}：
                        <span className="font-mono text-label">{maskKey(vendor.api_key)}</span>
                      </span>
                      <span className="inline-block size-1 rounded-full bg-separator-strong" aria-hidden />
                      <span>代理：{proxyText(vendor)}</span>
                    </div>

                    <VendorCardActions
                      vendor={vendor}
                      onEdit={() => setFormVendor({ vendor, editing: true })}
                      onToggle={(enabled) => toggleEnabled(vendor, enabled)}
                      onDelete={() => setDeleteTarget(vendor)}
                      onRecover={() => {
                        setActionError(null);
                        void api
                          .recoverVendorHealth(vendor.id)
                          .then(() => refreshAll())
                          .catch((error: unknown) => setActionError(errorMessage(error)));
                      }}
                      onRefreshModels={async () => {
                        setActionError(null);
                        try {
                          const outcome = await api.refreshVendorModels(vendor.id);
                          refreshAll();
                          return describeRefresh(outcome);
                        } catch (error) {
                          return { tone: 'danger' as const, text: errorMessage(error) };
                        }
                      }}
                      onTest={async () => {
                        setActionError(null);
                        try {
                          const outcome = await api.testVendorConnection(vendor);
                          return describeProbe(outcome);
                        } catch (error) {
                          return { tone: 'danger' as const, text: errorMessage(error) };
                        }
                      }}
                      hasIssues={badges.length > 0}
                    />
                  </div>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <AddVendorDialog
        open={addOpen}
        onOpenChange={setAddOpen}
        presets={presets}
        onSwitchCustom={() => {
          setAddOpen(false);
          setFormVendor({ vendor: emptyVendor(), editing: false });
        }}
        onCreated={() => {
          setAddOpen(false);
          refreshAll();
        }}
      />

      {formVendor ? (
        <VendorFormDialog
          key={formVendor.vendor.id || 'new'}
          open
          onOpenChange={(open) => {
            if (!open) setFormVendor(null);
          }}
          vendor={formVendor.vendor}
          editing={formVendor.editing}
          onSaved={() => {
            setFormVendor(null);
            refreshAll();
          }}
        />
      ) : null}

      <ConfirmDialog
        open={deleteTarget !== null}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        title={t('vendors.deleteTitle')}
        description={
          deleteTarget ? t('vendors.deleteDesc', { name: deleteTarget.name }) : undefined
        }
        confirmText={t('common.delete')}
        destructive
        busy={deleting}
        onConfirm={() => void confirmDelete()}
      />
    </div>
  );
}

interface VendorCardActionsProps {
  vendor: Vendor;
  hasIssues: boolean;
  onEdit: () => void;
  onToggle: (enabled: boolean) => void;
  onDelete: () => void;
  onRecover: () => void;
  onRefreshModels: () => Promise<ProbeSummary>;
  onTest: () => Promise<ProbeSummary>;
}

function VendorCardActions({
  vendor,
  hasIssues,
  onEdit,
  onToggle,
  onDelete,
  onRecover,
  onRefreshModels,
  onTest,
}: VendorCardActionsProps) {
  const [testing, setTesting] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [result, setResult] = useState<ProbeSummary | null>(null);

  const runTest = async () => {
    setTesting(true);
    setResult(null);
    try {
      setResult(await onTest());
    } finally {
      setTesting(false);
    }
  };

  const runRefresh = async () => {
    setRefreshing(true);
    setResult(null);
    try {
      setResult(await onRefreshModels());
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <div className="mt-3 space-y-2 border-t border-separator pt-3">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-2">
        <label className="flex items-center gap-2 text-xs text-label-2">
          <Switch
            aria-label={`启用 ${vendor.name}`}
            checked={vendor.enabled}
            onCheckedChange={onToggle}
          />
          <span className="hidden min-[1000px]:inline">
            {vendor.enabled ? t('common.enabled') : t('common.disabled')}
          </span>
        </label>
        <div className="flex flex-wrap items-center gap-1 sm:ml-auto">
          <Button variant="secondary" size="sm" className="px-2" onClick={onEdit}>
            {t('common.edit')}
          </Button>
          <Button variant="secondary" size="sm" className="px-2" loading={testing} onClick={() => void runTest()}>
            {testing ? t('common.testing') : t('vendors.test')}
          </Button>
          <Button variant="ghost" size="sm" className="px-2" loading={refreshing} onClick={() => void runRefresh()}>
            <RefreshCw aria-hidden />
            {t('vendors.refreshModels')}
          </Button>
          {hasIssues ? (
            <Button variant="secondary" size="sm" className="px-2" onClick={onRecover}>
              <ShieldCheck aria-hidden />
              {t('vendors.recover')}
            </Button>
          ) : null}
          <Button
            variant="ghost"
            size="sm"
            className="px-2 text-danger hover:bg-danger-soft"
            onClick={onDelete}
          >
            <Trash2 aria-hidden />
            {t('common.delete')}
          </Button>
        </div>
      </div>
      {result ? (
        <Notice tone={result.tone} role="status" className="select-text">
          {result.text}
        </Notice>
      ) : null}
    </div>
  );
}

interface AddVendorDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  presets: Preset[];
  onSwitchCustom: () => void;
  onCreated: () => void;
}

function AddVendorDialog({ open, onOpenChange, presets, onSwitchCustom, onCreated }: AddVendorDialogProps) {
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState<Preset | null>(null);
  const [apiKey, setApiKey] = useState('');
  const [name, setName] = useState('');
  const [showKey, setShowKey] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setQuery('');
    setSelected(null);
    setApiKey('');
    setName('');
    setShowKey(false);
    setError(null);
    setBusy(false);
  }, [open]);

  const filtered = useMemo(() => {
    const keyword = query.trim().toLowerCase();
    if (!keyword) return presets;
    return presets.filter(
      (preset) =>
        preset.name.toLowerCase().includes(keyword) || preset.id.toLowerCase().includes(keyword),
    );
  }, [presets, query]);

  const create = async () => {
    if (!selected) {
      setError('请先选择一个预置厂商');
      return;
    }
    if (!apiKey.trim()) {
      setError('请填写厂商密钥');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.createVendorFromPreset(selected.id, apiKey.trim(), name.trim() || undefined);
      onCreated();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent size="lg">
        <DialogHeader title={t('vendors.addTitle')} description={t('vendors.addDesc')} />
        <div className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative min-w-0 flex-1">
              <Search
                className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-label-3"
                aria-hidden
              />
              <Input
                aria-label={t('vendors.searchPresets')}
                placeholder={t('vendors.searchPresets')}
                className="pl-8"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </div>
            <Button variant="secondary" onClick={onSwitchCustom}>
              {t('vendors.custom')}
            </Button>
          </div>

          <div
            className="grid max-h-64 grid-cols-2 gap-1.5 overflow-y-auto rounded-[10px] border border-separator bg-fill p-1.5 sm:grid-cols-3"
            role="listbox"
            aria-label="厂商预置"
          >
            {filtered.length === 0 ? (
              <p className="col-span-full py-4 text-center text-sm text-label-2">
                {t('vendors.noPresetMatch')}
              </p>
            ) : (
              filtered.map((preset) => {
                const active = selected?.id === preset.id;
                return (
                  <button
                    key={preset.id}
                    type="button"
                    role="option"
                    aria-selected={active}
                    data-testid={`preset-${preset.id}`}
                    onClick={() => {
                      setSelected(preset);
                      setError(null);
                    }}
                    className={cn(
                      'rounded-[8px] border px-3 py-2 text-left text-sm outline-none transition-[background-color,border-color,box-shadow] duration-150 ease-fluid focus-visible:ring-[3px] focus-visible:ring-accent/35',
                      active
                        ? 'material-control border-accent/40 text-label shadow-control'
                        : 'border-transparent text-label hover:border-separator hover:bg-fill',
                    )}
                  >
                    <span className="block font-medium">{preset.name}</span>
                    <span className="mt-1 block truncate text-xs text-label-2">
                      {preset.endpoints.map((endpoint) => protocolLabel(endpoint.protocol)).join(' · ')}
                    </span>
                  </button>
                );
              })
            )}
          </div>

          {selected ? (
            <div className="space-y-3 rounded-[10px] border border-separator bg-fill p-3">
              <div className="text-xs text-label-2">
                <p className="font-medium text-label">{selected.name}</p>
                <ul className="mt-1 space-y-0.5">
                  {selected.endpoints.map((endpoint) => (
                    <li key={endpoint.protocol} className="break-all">
                      {protocolLabel(endpoint.protocol)}：<span className="font-mono">{displayBaseUrl(endpoint.base_url)}</span>
                    </li>
                  ))}
                </ul>
              </div>
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <Field htmlFor="preset-key" label={t('vendors.presetKey')} required>
                  <div className="flex items-center gap-1">
                    <Input
                      id="preset-key"
                      type={showKey ? 'text' : 'password'}
                      value={apiKey}
                      autoComplete="new-password"
                      spellCheck={false}
                      placeholder="粘贴厂商提供的 API Key"
                      onChange={(event) => setApiKey(event.target.value)}
                    />
                    <Button
                      variant="ghost"
                      size="icon"
                      aria-label={showKey ? t('vendors.hideKey') : t('vendors.showKey')}
                      onClick={() => setShowKey((value) => !value)}
                    >
                      {showKey ? <EyeOff aria-hidden /> : <Eye aria-hidden />}
                    </Button>
                  </div>
                </Field>
                <Field htmlFor="preset-name" label={t('vendors.presetNameOptional')}>
                  <Input
                    id="preset-name"
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                    placeholder={selected.name}
                  />
                </Field>
              </div>
              <Notice tone="info">{t('vendors.plaintextNotice')}</Notice>
            </div>
          ) : null}

          {error ? (
            <Notice tone="danger" role="alert" className="select-text">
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
          <Button variant="primary" loading={busy} disabled={!selected} onClick={() => void create()}>
            {t('vendors.presetCreate')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
