import { AlertTriangle } from 'lucide-react';
import { Button } from '@/components/ui/Button';
import { t } from '@/i18n/zh';

export interface ServerErrorBannerProps {
  /** 启动失败的原因。 */
  error: string;
  /** 点击“修改端口”时跳转到设置页。 */
  onFixPort: () => void;
}

/** 出口服务启动失败时显示在主界面顶部的引导条：原因 + 修改端口入口。 */
export function ServerErrorBanner({ error, onFixPort }: ServerErrorBannerProps) {
  return (
    <div
      role="alert"
      data-testid="server-error-banner"
      className="flex items-start gap-3 rounded-[10px] border border-danger/25 bg-danger-soft px-4 py-3 text-label"
    >
      <AlertTriangle className="mt-0.5 size-4 shrink-0 text-danger" aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-semibold">{t('status.errorPrefix')}</p>
        <p className="mt-0.5 select-text break-words text-xs text-label-2">{error}</p>
        <p className="mt-1 text-xs leading-relaxed text-label-2">
          常见原因是端口被其他程序占用。可以换一个端口并保存，服务会自动重启。
        </p>
      </div>
      <Button variant="secondary" size="sm" onClick={onFixPort}>
        {t('status.fixPort')}
      </Button>
    </div>
  );
}
