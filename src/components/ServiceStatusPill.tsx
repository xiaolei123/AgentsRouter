import { t } from '@/i18n/zh';
import { errorMessage, useInitErrorQuery, useStatusQuery } from '@/state/queries';
import { toCommandError } from '@/lib/shell';

/** 主界面顶栏右侧的出口服务状态胶囊。 */
export function ServiceStatusPill() {
  const statusQuery = useStatusQuery();
  const initQuery = useInitErrorQuery();
  const status = statusQuery.data;

  let tone: 'ok' | 'idle' | 'error' = 'idle';
  let label: string = t('status.starting');
  let detail: string | null = null;

  if (status) {
    if (status.running) {
      tone = 'ok';
      label = t('status.running');
      detail = status.base_url ?? `http://${status.host}:${status.port}`;
    } else {
      tone = status.error ? 'error' : 'idle';
      label = t('status.stopped');
      detail = status.error ?? null;
    }
  } else if (initQuery.data) {
    tone = 'error';
    label = t('status.stopped');
    detail = initQuery.data.message;
  } else if (statusQuery.error) {
    const shaped = toCommandError(statusQuery.error);
    if (shaped.code === 'service_starting') {
      tone = 'idle';
      label = t('status.starting');
    } else {
      tone = 'error';
      label = t('status.stopped');
      detail = errorMessage(statusQuery.error);
    }
  }

  const starting = tone === 'idle' && label === t('status.starting');
  const dotClass =
    tone === 'ok' ? 'bg-success-fill' : tone === 'error' ? 'bg-danger-fill' : 'bg-label-3';
  const boxClass =
    tone === 'ok'
      ? 'border-success/25 bg-success-soft text-label'
      : tone === 'error'
        ? 'border-danger/25 bg-danger-soft text-label'
        : 'border-separator bg-fill text-label-2';

  return (
    <div
      role="status"
      aria-label={`出口服务状态：${label}${detail ? ` ${detail}` : ''}`}
      className={`flex max-w-[30rem] items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs ${boxClass}`}
    >
      <span
        className={`size-2 shrink-0 rounded-full ${dotClass} ${starting ? 'animate-pulse-soft' : ''}`}
        aria-hidden
      />
      <span className="shrink-0 whitespace-nowrap font-medium">{label}</span>
      {detail ? (
        <span className="min-w-0 truncate font-mono text-xs text-label-2 max-[1040px]:hidden" title={detail}>
          {detail}
        </span>
      ) : null}
    </div>
  );
}
