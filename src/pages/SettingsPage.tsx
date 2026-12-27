import { useEffect, useRef, useState, type ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { Eye, EyeOff, FolderOpen, Play, RefreshCw, RotateCcw, Square } from 'lucide-react';
import { PageHeader } from '@/components/PageHeader';
import { CopyButton } from '@/components/CopyButton';
import { Button } from '@/components/ui/Button';
import { Badge, Card, CardDescription, SectionTitle } from '@/components/ui/Card';
import { ConfirmDialog } from '@/components/ui/Dialog';
import { Field } from '@/components/ui/Field';
import { Input } from '@/components/ui/Input';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { Notice } from '@/components/ui/Notice';
import { Segmented } from '@/components/ui/Segmented';
import { Switch } from '@/components/ui/Switch';
import { t } from '@/i18n/zh';
import { api } from '@/lib/api';
import { maskKey } from '@/lib/format';
import { setThemePreference, useThemePreference } from '@/lib/theme';
import type { Settings } from '@/lib/types';
import {
  KEYS,
  errorMessage,
  useAutostartQuery,
  useDataDirQuery,
  useInitErrorQuery,
  useSettingsQuery,
  useStatusQuery,
} from '@/state/queries';

const HOST_OPTIONS = ['127.0.0.1', 'localhost', '::1'] as const;

interface SettingsForm {
  listenHost: string;
  listenPort: string;
  requireAccessKey: boolean;
  maxAttempts: string;
  sessionAffinity: boolean;
}

function formFrom(settings: Settings): SettingsForm {
  return {
    listenHost: settings.listen_host,
    listenPort: String(settings.listen_port),
    requireAccessKey: settings.require_access_key,
    maxAttempts: String(settings.max_attempts),
    sessionAffinity: settings.session_affinity,
  };
}

function SettingsGroup({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  return (
    <section aria-label={label}>
      <SectionTitle>{label}</SectionTitle>
      {children}
    </section>
  );
}

function SettingsRow({
  title,
  description,
  children,
  className,
}: {
  title: string;
  description?: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div className={`flex items-start justify-between gap-4 px-4 py-3.5 ${className ?? ''}`}>
      <div className="min-w-0">
        <p className="text-sm text-label">{title}</p>
        {description ? <p className="mt-0.5 text-xs leading-relaxed text-label-2">{description}</p> : null}
      </div>
      <div className="flex shrink-0 items-center gap-2 pt-0.5">{children}</div>
    </div>
  );
}

export interface SettingsPageProps {
  /** 顶部启动失败横幅点击“修改端口”时递增，用来聚焦端口输入框。 */
  focusPortSignal?: number;
}

export function SettingsPage({ focusPortSignal = 0 }: SettingsPageProps) {
  const queryClient = useQueryClient();
  const settingsQuery = useSettingsQuery();
  const statusQuery = useStatusQuery();
  const initQuery = useInitErrorQuery();
  const autostartQuery = useAutostartQuery();
  const dataDirQuery = useDataDirQuery();

  const settings = settingsQuery.data;
  const status = statusQuery.data;
  const initError = initQuery.data ?? null;

  const [form, setForm] = useState<SettingsForm | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [serverBusy, setServerBusy] = useState<'start' | 'stop' | 'restart' | null>(null);
  const [showKey, setShowKey] = useState(false);
  const [regenOpen, setRegenOpen] = useState(false);
  const [regenerating, setRegenerating] = useState(false);
  const [keyNotice, setKeyNotice] = useState<string | null>(null);
  const [catalogBusy, setCatalogBusy] = useState(false);
  const [catalogMessage, setCatalogMessage] = useState<{ tone: 'success' | 'danger'; text: string } | null>(
    null,
  );
  const themePreference = useThemePreference();
  const portInputRef = useRef<HTMLInputElement>(null);
  const handledFocusSignal = useRef(0);

  useEffect(() => {
    if (settings) setForm(formFrom(settings));
  }, [settings]);

  // 从启动失败横幅点“修改端口”过来时，直接聚焦并选中端口输入框。
  const formReady = form !== null;
  useEffect(() => {
    if (focusPortSignal > 0 && formReady && handledFocusSignal.current !== focusPortSignal) {
      handledFocusSignal.current = focusPortSignal;
      portInputRef.current?.focus();
      portInputRef.current?.select();
    }
  }, [focusPortSignal, formReady]);

  const updateForm = (patch: Partial<SettingsForm>) => {
    setForm((current) => (current ? { ...current, ...patch } : current));
    setSaved(false);
    setError(null);
  };

  const refreshAfterSettings = () => {
    void queryClient.invalidateQueries({ queryKey: KEYS.status });
    void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
    void queryClient.invalidateQueries({ queryKey: KEYS.routes });
  };

  const saveSettings = async () => {
    if (!settings || !form) return;
    const port = Number(form.listenPort);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      setError(t('settings.portInvalid'));
      return;
    }
    const maxAttempts = Number(form.maxAttempts);
    if (!Number.isInteger(maxAttempts) || maxAttempts < 1) {
      setError(t('settings.attemptsInvalid'));
      return;
    }
    setSaving(true);
    setError(null);
    setSaved(false);
    try {
      const updated = await api.updateSettings({
        ...settings,
        listen_host: form.listenHost,
        listen_port: port,
        require_access_key: form.requireAccessKey,
        max_attempts: maxAttempts,
        session_affinity: form.sessionAffinity,
      });
      queryClient.setQueryData(KEYS.settings, updated);
      setSaved(true);
      refreshAfterSettings();
    } catch (err) {
      setError(errorMessage(err));
      // 端口冲突时服务层会把状态标记为启动失败，刷新状态让顶部横幅同步显示。
      void queryClient.invalidateQueries({ queryKey: KEYS.status });
    } finally {
      setSaving(false);
    }
  };

  const controlServer = async (action: 'start' | 'stop' | 'restart') => {
    setServerBusy(action);
    setError(null);
    try {
      const next =
        action === 'start'
          ? await api.startServer()
          : action === 'stop'
            ? await api.stopServer()
            : await api.restartServer();
      queryClient.setQueryData(KEYS.status, next);
      refreshAfterSettings();
    } catch (err) {
      setError(errorMessage(err));
      void queryClient.invalidateQueries({ queryKey: KEYS.status });
    } finally {
      setServerBusy(null);
    }
  };

  const regenerate = async () => {
    setRegenerating(true);
    setError(null);
    try {
      const updated = await api.regenerateAccessKey();
      queryClient.setQueryData(KEYS.settings, updated);
      setRegenOpen(false);
      setKeyNotice('访问密钥已重新生成，旧密钥已失效');
      void queryClient.invalidateQueries({ queryKey: KEYS.connectInfo });
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setRegenerating(false);
    }
  };

  const toggleAutostart = async (next: boolean) => {
    setError(null);
    try {
      await api.setAutostart(next);
      queryClient.setQueryData(KEYS.autostart, next);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const openDataDir = async () => {
    setError(null);
    try {
      await api.openDataDir();
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const updateCatalog = async () => {
    setCatalogBusy(true);
    setCatalogMessage(null);
    try {
      const update = await api.updateModelCatalog();
      setCatalogMessage({
        tone: 'success',
        text: t('settings.catalogUpdated', {
          models: update.models,
          date: update.fetched_at ?? t('common.unknown'),
        }),
      });
      void queryClient.invalidateQueries({ queryKey: KEYS.models });
      void queryClient.invalidateQueries({ queryKey: KEYS.routes });
    } catch (err) {
      setCatalogMessage({ tone: 'danger', text: errorMessage(err) });
    } finally {
      setCatalogBusy(false);
    }
  };

  const running = status?.running ?? false;
  const startupError = status?.error ?? null;

  return (
    <div>
      <PageHeader subtitle={t('settings.subtitle')} />

      <div className="space-y-5">
        {initError ? (
          <Notice tone="danger" role="alert" data-testid="init-error-notice" className="select-text">
            <p className="font-semibold">
              {t('settings.initError')}：{initError.message}
            </p>
            <p className="mt-1">{t('settings.initErrorHint')}</p>
          </Notice>
        ) : null}

        {error ? (
          <Notice tone="danger" role="alert" data-testid="settings-error" className="select-text">
            {error}
          </Notice>
        ) : null}

        <SettingsGroup label={t('settings.appearance')}>
          <Card className="p-0">
            <SettingsRow title={t('settings.theme')} description={t('settings.themeHint')}>
              <Segmented
                ariaLabel={t('settings.theme')}
                value={themePreference}
                onChange={setThemePreference}
                options={[
                  { value: 'system', label: t('settings.themeSystem') },
                  { value: 'light', label: t('settings.themeLight') },
                  { value: 'dark', label: t('settings.themeDark') },
                ]}
              />
            </SettingsRow>
          </Card>
        </SettingsGroup>

        <SettingsGroup label="服务">
          <Card className="p-0">
            <div className="flex flex-wrap items-start justify-between gap-3 px-4 py-3.5">
              <div className="min-w-0">
                <p className="text-sm font-medium text-label">{t('settings.service')}</p>
                <div className="mt-1.5 flex flex-wrap items-center gap-2 text-sm">
                  <Badge tone={running ? 'success' : startupError ? 'danger' : 'neutral'} dot>
                    {running ? t('status.running') : t('status.stopped')}
                  </Badge>
                  {running && status?.base_url ? (
                    <span className="font-mono text-xs text-label">{status.base_url}</span>
                  ) : null}
                </div>
                {startupError ? (
                  <p className="mt-2 select-text text-xs text-danger" data-testid="startup-error-reason">
                    启动失败原因：{startupError}
                  </p>
                ) : null}
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                <Button
                  variant="secondary"
                  size="sm"
                  loading={serverBusy === 'start'}
                  disabled={!status || running}
                  onClick={() => void controlServer('start')}
                >
                  <Play aria-hidden />
                  {t('settings.start')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  loading={serverBusy === 'stop'}
                  disabled={!running}
                  onClick={() => void controlServer('stop')}
                >
                  <Square aria-hidden />
                  {t('settings.stop')}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  loading={serverBusy === 'restart'}
                  disabled={!status}
                  onClick={() => void controlServer('restart')}
                >
                  <RotateCcw aria-hidden />
                  {t('settings.restart')}
                </Button>
              </div>
            </div>
          </Card>
        </SettingsGroup>

        <SettingsGroup label="监听与路由">
          <Card className="p-0">
            {settings && form ? (
              <>
                <div className="grid grid-cols-1 gap-3 border-b border-separator px-4 py-4 sm:grid-cols-3">
                  <Field htmlFor="settings-host" label={t('settings.listenHost')}>
                    <NativeSelect
                      id="settings-host"
                      value={form.listenHost}
                      onChange={(event) => updateForm({ listenHost: event.target.value })}
                    >
                      {HOST_OPTIONS.map((host) => (
                        <option key={host} value={host}>
                          {host}
                        </option>
                      ))}
                    </NativeSelect>
                  </Field>
                  <Field htmlFor="settings-port" label={t('settings.listenPort')}>
                    <Input
                      ref={portInputRef}
                      id="settings-port"
                      type="number"
                      min={1}
                      max={65535}
                      value={form.listenPort}
                      aria-invalid={error === t('settings.portInvalid') || undefined}
                      onChange={(event) => updateForm({ listenPort: event.target.value })}
                    />
                  </Field>
                  <Field
                    htmlFor="settings-max-attempts"
                    label={t('settings.attempts')}
                    hint={t('settings.attemptsHint')}
                  >
                    <Input
                      id="settings-max-attempts"
                      type="number"
                      min={1}
                      value={form.maxAttempts}
                      onChange={(event) => updateForm({ maxAttempts: event.target.value })}
                    />
                  </Field>
                </div>

                <div className="divide-y divide-separator border-b border-separator">
                  <SettingsRow
                    title={t('settings.sessionAffinity')}
                    description={t('settings.sessionAffinityHint')}
                  >
                    <Switch
                      aria-label={t('settings.sessionAffinity')}
                      checked={form.sessionAffinity}
                      onCheckedChange={(checked) => updateForm({ sessionAffinity: checked })}
                    />
                  </SettingsRow>

                  <SettingsRow title={t('settings.keyCheck')} description={t('settings.accessKeyHint')}>
                    <Switch
                      aria-label={t('settings.keyCheck')}
                      checked={form.requireAccessKey}
                      onCheckedChange={(checked) => updateForm({ requireAccessKey: checked })}
                    />
                  </SettingsRow>
                </div>

                {!form.requireAccessKey ? (
                  <div className="px-4 pt-3">
                    <Notice tone="warning" role="alert" data-testid="key-check-risk">
                      {t('settings.keyCheckRisk')}
                    </Notice>
                  </div>
                ) : null}

                <div className="flex flex-wrap items-center gap-3 px-4 py-3.5">
                  <Button variant="primary" loading={saving} onClick={() => void saveSettings()}>
                    {t('settings.saveSettings')}
                  </Button>
                  {saved ? (
                    <span className="text-xs text-success" role="status">
                      {t('settings.saved')}
                    </span>
                  ) : null}
                </div>
              </>
            ) : (
              <p className="px-4 py-4 text-sm text-label-2">
                {settingsQuery.isError ? errorMessage(settingsQuery.error) : t('common.loading')}
              </p>
            )}
          </Card>
        </SettingsGroup>

        {settings ? (
          <SettingsGroup label={t('settings.accessKey')}>
            <Card className="p-0">
              <div className="px-4 py-3.5">
                <CardDescription className="mt-0">{t('settings.accessKeyHint')}</CardDescription>
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  <code
                    data-testid="settings-access-key"
                    className="min-w-0 flex-1 break-all rounded-[6px] bg-fill px-3 py-2 font-mono text-xs leading-relaxed text-label"
                  >
                    {showKey ? settings.access_key : maskKey(settings.access_key)}
                  </code>
                  <Button
                    variant="ghost"
                    size="sm"
                    aria-label={showKey ? t('connect.hideKey') : t('connect.showKey')}
                    onClick={() => setShowKey((value) => !value)}
                  >
                    {showKey ? <EyeOff aria-hidden /> : <Eye aria-hidden />}
                    {showKey ? t('connect.hideKey') : t('connect.showKey')}
                  </Button>
                  <CopyButton
                    text={settings.access_key}
                    label={t('connect.copyKey')}
                    showText
                    variant="secondary"
                    size="sm"
                  />
                  <Button variant="secondary" size="sm" onClick={() => setRegenOpen(true)}>
                    <RefreshCw aria-hidden />
                    {t('settings.regenerate')}
                  </Button>
                </div>
                {keyNotice ? (
                  <Notice tone="success" className="mt-3" role="status">
                    {keyNotice}
                  </Notice>
                ) : null}
              </div>
            </Card>
          </SettingsGroup>
        ) : null}

        <SettingsGroup label="启动与数据">
          <Card className="divide-y divide-separator p-0">
            <SettingsRow title={t('settings.autostart')} description={t('settings.autostartHint')}>
              <span className="text-xs text-label-2">
                {autostartQuery.data ? '已开启' : '已关闭'}
              </span>
              <Switch
                aria-label={t('settings.autostart')}
                checked={autostartQuery.data ?? false}
                disabled={autostartQuery.data === undefined}
                onCheckedChange={(checked) => void toggleAutostart(checked)}
              />
            </SettingsRow>

            <div className="px-4 py-3.5">
              <p className="text-sm text-label">{t('settings.dataDir')}</p>
              <p className="mt-0.5 text-xs leading-relaxed text-label-2">{t('settings.dataDirHint')}</p>
              <div className="mt-2.5 flex flex-wrap items-center gap-2">
                <code
                  data-testid="data-dir-path"
                  className="min-w-0 flex-1 break-all rounded-[6px] bg-fill px-3 py-2 font-mono text-xs leading-relaxed text-label"
                >
                  {dataDirQuery.data ?? (dataDirQuery.isError ? errorMessage(dataDirQuery.error) : '…')}
                </code>
                <Button variant="secondary" size="sm" onClick={() => void openDataDir()}>
                  <FolderOpen aria-hidden />
                  {t('settings.openDataDir')}
                </Button>
              </div>
            </div>

            <div className="px-4 py-3.5">
              <p className="text-sm text-label">{t('settings.catalog')}</p>
              <p className="mt-0.5 text-xs leading-relaxed text-label-2">{t('settings.catalogHint')}</p>
              <div className="mt-2.5 flex flex-wrap items-center gap-2">
                <Button variant="secondary" size="sm" loading={catalogBusy} onClick={() => void updateCatalog()}>
                  <RefreshCw aria-hidden />
                  {catalogBusy ? t('settings.catalogUpdating') : t('settings.updateCatalog')}
                </Button>
                {catalogMessage ? (
                  <span
                    role={catalogMessage.tone === 'danger' ? 'alert' : 'status'}
                    className={`text-xs ${catalogMessage.tone === 'danger' ? 'text-danger' : 'text-success'}`}
                  >
                    {catalogMessage.text}
                  </span>
                ) : null}
              </div>
            </div>
          </Card>
        </SettingsGroup>
      </div>

      <ConfirmDialog
        open={regenOpen}
        onOpenChange={setRegenOpen}
        title={t('settings.regenerateTitle')}
        description={t('settings.regenerateDesc')}
        confirmText={t('settings.regenerate')}
        destructive
        busy={regenerating}
        onConfirm={() => void regenerate()}
      />
    </div>
  );
}
