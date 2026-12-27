import { useMemo, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { ArrowDown, ArrowUp, ListOrdered, Pencil, Plus, Trash2, X } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { TargetChain } from '@/components/TargetChain';
import { Button } from '@/components/ui/Button';
import { Badge, Card, CardDescription, CardTitle } from '@/components/ui/Card';
import { ConfirmDialog, Dialog, DialogClose, DialogContent, DialogFooter, DialogHeader } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { Input } from '@/components/ui/Input';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { protocolLabel, type RouteOverview, type RouteRule } from '@/lib/types';
import { KEYS, errorMessage, useModelsQuery, useRouteOverviewQuery } from '@/state/queries';

export function RoutesPage() {
  const queryClient = useQueryClient();
  const overviewQuery = useRouteOverviewQuery();
  const modelsQuery = useModelsQuery();
  const overview = overviewQuery.data;
  const models = modelsQuery.data ?? [];

  const [error, setError] = useState<string | null>(null);
  const [aliasDialog, setAliasDialog] = useState<{ open: boolean; rule: RouteRule | null }>({
    open: false,
    rule: null,
  });
  const [deleteAlias, setDeleteAlias] = useState<RouteRule | null>(null);
  const [deleting, setDeleting] = useState(false);

  const refreshRoutes = () => {
    void queryClient.invalidateQueries({ queryKey: KEYS.routes });
    void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
    void queryClient.invalidateQueries({ queryKey: KEYS.models });
  };

  if (overviewQuery.isLoading) {
    return <p className="text-sm text-label-2">{t('common.loading')}</p>;
  }
  if (!overview) {
    return (
      <Notice tone="danger" role="alert">
        {overviewQuery.error ? errorMessage(overviewQuery.error) : t('common.error')}
      </Notice>
    );
  }

  const vendorName = (id: string) =>
    overview.vendors.find((vendor) => vendor.id === id)?.name ?? id;

  const moveVendor = (index: number, delta: number) => {
    const target = index + delta;
    if (target < 0 || target >= overview.vendors.length) return;
    const ids = overview.vendors.map((vendor) => vendor.id);
    const [moved] = ids.splice(index, 1);
    if (moved === undefined) return;
    ids.splice(target, 0, moved);
    setError(null);
    void api
      .reorderVendors(ids)
      .then(() => {
        void queryClient.invalidateQueries({ queryKey: KEYS.routes });
        void queryClient.invalidateQueries({ queryKey: KEYS.vendors });
        void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
      })
      .catch((err: unknown) => setError(errorMessage(err)));
  };

  const ruleTargets = (name: string) => overview.rules.find((rule) => rule.name === name)?.targets ?? [];

  const changeExclusion = async (routeName: string, vendorId: string, exclude: boolean) => {
    setError(null);
    const route = overview.routes.find((item) => item.name === routeName);
    if (!route) return;
    const targets = ruleTargets(routeName);
    const excluded = exclude
      ? Array.from(new Set([...route.excluded_vendors, vendorId]))
      : route.excluded_vendors.filter((id) => id !== vendorId);
    try {
      if (excluded.length === 0 && targets.length === 0) {
        await api.deleteRouteRule(routeName);
      } else {
        await api.saveRouteRule({ name: routeName, targets, excluded_vendors: excluded });
      }
      refreshRoutes();
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const confirmDeleteAlias = async () => {
    if (!deleteAlias) return;
    setDeleting(true);
    setError(null);
    try {
      await api.deleteRouteRule(deleteAlias.name);
      setDeleteAlias(null);
      refreshRoutes();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setDeleting(false);
    }
  };

  const aliases = overview.rules.filter((rule) => rule.targets.length > 0);
  const autoRoutes = overview.routes.filter((route) => !route.is_alias);

  return (
    <div>
      <PageHeader
        subtitle={t('routes.subtitle')}
        actions={
          <Button variant="primary" onClick={() => setAliasDialog({ open: true, rule: null })}>
            <Plus aria-hidden />
            {t('routes.addAlias')}
          </Button>
        }
      />

      {error ? (
        <Notice tone="danger" role="alert" className="mb-4">
          {error}
        </Notice>
      ) : null}

      <div className="space-y-6">
        <Card>
          <div className="flex items-start gap-2.5">
            <div className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-[7px] bg-fill text-label-2">
              <ListOrdered className="size-4" aria-hidden />
            </div>
            <div className="min-w-0">
              <CardTitle>{t('routes.vendorOrder')}</CardTitle>
              <CardDescription>{t('routes.vendorOrderHint')}</CardDescription>
            </div>
          </div>
          {overview.vendors.length === 0 ? (
            <p className="mt-3 text-sm text-label-2">{t('routes.noVendors')}</p>
          ) : (
            <ol
              className="mt-3 overflow-hidden rounded-[10px] border border-separator bg-fill/30"
              data-testid="vendor-order-list"
            >
              {overview.vendors.map((vendor, index) => (
                <li
                  key={vendor.id}
                  className="flex items-center gap-2 border-b border-separator px-3 py-2 text-sm last:border-b-0"
                >
                  <span className="flex size-5 shrink-0 items-center justify-center rounded-full bg-panel text-xs font-medium tabular-nums text-label-2 shadow-control">
                    {index + 1}
                  </span>
                  <span className="min-w-0 flex-1 truncate font-medium text-label">{vendor.name}</span>
                  <Badge tone={vendor.enabled ? 'success' : 'neutral'} dot>
                    {vendor.enabled ? t('common.enabled') : t('common.disabled')}
                  </Badge>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={t('routes.moveUp', { name: vendor.name })}
                    disabled={index === 0}
                    onClick={() => moveVendor(index, -1)}
                  >
                    <ArrowUp aria-hidden />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={t('routes.moveDown', { name: vendor.name })}
                    disabled={index === overview.vendors.length - 1}
                    onClick={() => moveVendor(index, 1)}
                  >
                    <ArrowDown aria-hidden />
                  </Button>
                </li>
              ))}
            </ol>
          )}
        </Card>

        <section aria-label={t('routes.publicRoutes')}>
          <h2 className="mb-2 text-sm font-semibold text-label">{t('routes.publicRoutes')}</h2>
          {autoRoutes.length === 0 ? (
            <Card className="px-6 py-8 text-center text-sm text-label-2">{t('routes.empty')}</Card>
          ) : (
            <div className="overflow-hidden rounded-panel border border-separator bg-panel">
              {autoRoutes.map((route) => {
                const ordered = overview.vendors.filter((vendor) => vendor.enabled);
                const candidates = ordered.filter((vendor) => !route.excluded_vendors.includes(vendor.id));
                return (
                  <div
                    key={route.name}
                    data-testid={`route-card-${route.name}`}
                    className="border-b border-separator p-4 last:border-b-0"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-mono text-sm font-semibold text-label">{route.name}</span>
                      <Badge tone="neutral">{t('routes.auto')}</Badge>
                      <span className="text-xs tabular-nums text-label-2">
                        {t('routes.targets')}：{route.targets.length}
                      </span>
                    </div>

                    {route.targets.length === 0 ? (
                      <p className="mt-2 text-xs text-warning">{t('routes.noTargets')}</p>
                    ) : (
                      <div className="mt-2.5">
                        <TargetChain
                          items={route.targets.map((target, index) => ({
                            key: `${target.vendor_id}-${index}`,
                            vendorName: target.vendor_name,
                            model: target.upstream_model,
                            protocol: protocolLabel(target.protocol),
                            healthy: target.healthy,
                            statusLabel: target.healthy
                              ? t('routes.targetHealthy')
                              : t('routes.targetUnhealthy'),
                          }))}
                        />
                      </div>
                    )}

                    <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t border-separator pt-2.5">
                      <span className="text-xs text-label-2">{t('routes.excluded')}：</span>
                      {route.excluded_vendors.length === 0 ? (
                        <span className="text-xs text-label-3">{t('common.none')}</span>
                      ) : (
                        route.excluded_vendors.map((vendorId) => (
                          <Button
                            key={vendorId}
                            variant="secondary"
                            size="sm"
                            aria-label={t('routes.restoreVendor', { name: vendorName(vendorId) })}
                            onClick={() => void changeExclusion(route.name, vendorId, false)}
                          >
                            <X aria-hidden />
                            {vendorName(vendorId)} · {t('routes.restore')}
                          </Button>
                        ))
                      )}
                      {candidates.length > 0 ? (
                        <span className="ml-auto flex flex-wrap items-center gap-1">
                          {candidates.map((vendor) => (
                            <Button
                              key={vendor.id}
                              variant="ghost"
                              size="sm"
                              aria-label={t('routes.excludeVendor', { name: vendor.name })}
                              onClick={() => void changeExclusion(route.name, vendor.id, true)}
                            >
                              {t('routes.exclude')} {vendor.name}
                            </Button>
                          ))}
                        </span>
                      ) : null}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>

        <section aria-label={t('routes.aliases')}>
          <h2 className="mb-1 text-sm font-semibold text-label">{t('routes.aliases')}</h2>
          <p className="mb-2 text-xs leading-relaxed text-label-2">{t('routes.aliasesHint')}</p>
          {aliases.length === 0 ? (
            <Card className="px-6 py-8 text-center text-sm text-label-2">{t('routes.noAliases')}</Card>
          ) : (
            <div className="overflow-hidden rounded-panel border border-separator bg-panel">
              {aliases.map((rule) => (
                <div
                  key={rule.name}
                  data-testid={`alias-card-${rule.name}`}
                  className="border-b border-separator p-4 last:border-b-0"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-sm font-semibold text-label">{rule.name}</span>
                    <Badge tone="info">{t('routes.alias')}</Badge>
                    <span className="ml-auto flex items-center gap-0.5">
                      <Button
                        variant="ghost"
                        size="sm"
                        aria-label={`${t('common.edit')} ${rule.name}`}
                        onClick={() => setAliasDialog({ open: true, rule })}
                      >
                        <Pencil aria-hidden />
                        {t('common.edit')}
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        className="text-danger hover:bg-danger-soft"
                        aria-label={`${t('common.delete')} ${rule.name}`}
                        onClick={() => setDeleteAlias(rule)}
                      >
                        <Trash2 aria-hidden />
                      </Button>
                    </span>
                  </div>
                  <div className="mt-2.5">
                    <TargetChain
                      items={rule.targets.map((target, index) => ({
                        key: `${target.vendor_id}-${index}`,
                        vendorName: vendorName(target.vendor_id),
                        model: target.model,
                      }))}
                    />
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>

      {aliasDialog.open ? (
        <AliasDialog
          key={aliasDialog.rule?.name ?? 'new-alias'}
          rule={aliasDialog.rule}
          overview={overview}
          models={models}
          onClose={() => setAliasDialog({ open: false, rule: null })}
          onSaved={() => {
            setAliasDialog({ open: false, rule: null });
            refreshRoutes();
          }}
        />
      ) : null}

      <ConfirmDialog
        open={deleteAlias !== null}
        onOpenChange={(open) => {
          if (!open) setDeleteAlias(null);
        }}
        title={t('routes.deleteAliasTitle')}
        description={deleteAlias ? t('routes.deleteAliasDesc', { name: deleteAlias.name }) : undefined}
        confirmText={t('common.delete')}
        destructive
        busy={deleting}
        onConfirm={() => void confirmDeleteAlias()}
      />
    </div>
  );
}

interface AliasDialogProps {
  rule: RouteRule | null;
  overview: RouteOverview;
  models: Array<{ vendor_id: string; model_id: string }>;
  onClose: () => void;
  onSaved: () => void;
}

function AliasDialog({ rule, overview, models, onClose, onSaved }: AliasDialogProps) {
  const enabledVendors = overview.vendors.filter((vendor) => vendor.enabled);
  const defaultVendor = enabledVendors[0]?.id ?? overview.vendors[0]?.id ?? '';
  const [name, setName] = useState(rule?.name ?? '');
  const [targets, setTargets] = useState<Array<{ vendor_id: string; model: string }>>(
    rule && rule.targets.length > 0
      ? rule.targets.map((target) => ({ vendor_id: target.vendor_id, model: target.model }))
      : [{ vendor_id: defaultVendor, model: '' }],
  );
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const vendorOptions = useMemo(() => overview.vendors, [overview.vendors]);

  const updateTarget = (index: number, patch: Partial<{ vendor_id: string; model: string }>) => {
    setTargets((current) =>
      current.map((target, targetIndex) => (targetIndex === index ? { ...target, ...patch } : target)),
    );
  };

  const moveTarget = (index: number, delta: number) => {
    const to = index + delta;
    if (to < 0 || to >= targets.length) return;
    setTargets((current) => {
      const next = [...current];
      const [moved] = next.splice(index, 1);
      if (moved === undefined) return current;
      next.splice(to, 0, moved);
      return next;
    });
  };

  const save = async () => {
    const trimmedName = name.trim();
    if (!trimmedName) {
      setError(t('routes.aliasNameRequired'));
      return;
    }
    if (targets.length === 0) {
      setError(t('routes.aliasTargetRequired'));
      return;
    }
    if (targets.some((target) => !target.vendor_id || target.model.trim() === '')) {
      setError('请为每个目标选择厂商并填写上游模型名');
      return;
    }
    const existing = overview.rules.find((item) => item.name === trimmedName);
    setBusy(true);
    setError(null);
    try {
      await api.saveRouteRule({
        name: trimmedName,
        targets: targets.map((target) => ({ vendor_id: target.vendor_id, model: target.model.trim() })),
        excluded_vendors: existing?.excluded_vendors ?? [],
      });
      onSaved();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent className="w-[min(94vw,640px)]">
        <DialogHeader
          title={rule ? `${t('common.edit')} · ${rule.name}` : t('routes.addAlias')}
          description={t('routes.aliasesHint')}
        />
        <div className="space-y-4">
          <Field htmlFor="alias-name" label={t('routes.aliasName')} required>
            <Input
              id="alias-name"
              value={name}
              spellCheck={false}
              placeholder="例如：coding"
              onChange={(event) => setName(event.target.value)}
            />
          </Field>

          <div className="space-y-2">
            <p className="text-xs font-semibold text-label-2">{t('routes.targets')}</p>
            {targets.length === 0 ? (
              <p className="text-xs text-warning">{t('routes.aliasTargetRequired')}</p>
            ) : null}
            {targets.map((target, index) => (
              <div
                key={index}
                className="flex items-start gap-2 rounded-[10px] border border-separator bg-fill/30 p-2"
              >
                <span className="mt-1.5 flex size-5 shrink-0 items-center justify-center rounded-full bg-panel text-xs font-medium tabular-nums text-label-2 shadow-control">
                  {index + 1}
                </span>
                <div className="grid min-w-0 flex-1 grid-cols-1 gap-2 sm:grid-cols-[minmax(0,170px)_1fr]">
                  <NativeSelect
                    aria-label={`${t('routes.targetVendor')} ${index + 1}`}
                    value={target.vendor_id}
                    onChange={(event) => updateTarget(index, { vendor_id: event.target.value })}
                  >
                    {vendorOptions.length === 0 ? <option value="">{t('common.none')}</option> : null}
                    {vendorOptions.map((vendor) => (
                      <option key={vendor.id} value={vendor.id}>
                        {vendor.name}
                        {vendor.enabled ? '' : `（${t('common.disabled')}）`}
                      </option>
                    ))}
                  </NativeSelect>
                  <div>
                    <Input
                      aria-label={`${t('routes.targetModel')} ${index + 1}`}
                      value={target.model}
                      spellCheck={false}
                      list={`alias-models-${index}`}
                      placeholder={t('routes.targetModel')}
                      onChange={(event) => updateTarget(index, { model: event.target.value })}
                    />
                    <datalist id={`alias-models-${index}`}>
                      {models
                        .filter((model) => model.vendor_id === target.vendor_id)
                        .map((model) => (
                          <option key={model.model_id} value={model.model_id} />
                        ))}
                    </datalist>
                  </div>
                </div>
                <div className="flex shrink-0 items-center">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={`上移第 ${index + 1} 个目标`}
                    disabled={index === 0}
                    onClick={() => moveTarget(index, -1)}
                  >
                    <ArrowUp aria-hidden />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={`下移第 ${index + 1} 个目标`}
                    disabled={index === targets.length - 1}
                    onClick={() => moveTarget(index, 1)}
                  >
                    <ArrowDown aria-hidden />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-7 text-danger hover:bg-danger-soft"
                    aria-label={t('routes.removeTarget', { index: index + 1 })}
                    onClick={() => setTargets((current) => current.filter((_, i) => i !== index))}
                  >
                    <Trash2 aria-hidden />
                  </Button>
                </div>
              </div>
            ))}
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setTargets((current) => [...current, { vendor_id: defaultVendor, model: '' }])}
            >
              <Plus aria-hidden />
              {t('routes.addTarget')}
            </Button>
          </div>

          {error ? (
            <Notice tone="danger" role="alert">
              {error}
            </Notice>
          ) : null}
        </div>
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="ghost" disabled={busy} onClick={onClose}>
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
