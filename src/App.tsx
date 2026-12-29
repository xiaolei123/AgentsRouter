import { useEffect, useState, type ComponentType } from 'react';
import {
  BarChart3,
  Building2,
  Cpu,
  LockKeyhole,
  PlugZap,
  Route as RouteIcon,
  ScrollText,
  Settings2,
  Waypoints,
} from 'lucide-react';
import { EditContextMenu } from '@/components/EditContextMenu';
import { ServerErrorBanner } from '@/components/ServerErrorBanner';
import { WindowControls, WindowToolbar } from '@/components/WindowTitleBar';
import { TooltipProvider } from '@/components/ui/Tooltip';
import { t, type CopyKey } from '@/i18n/zh';
import { cn, focusRing } from '@/lib/cn';
import { toCommandError } from '@/lib/shell';
import { useSystemTheme, useThemePreference } from '@/lib/theme';
import { enableNativeGlass } from '@/lib/window';
import { ConnectPage } from '@/pages/ConnectPage';
import { LogsPage } from '@/pages/LogsPage';
import { ModelsPage } from '@/pages/ModelsPage';
import { RoutesPage } from '@/pages/RoutesPage';
import { SettingsPage } from '@/pages/SettingsPage';
import { StatsPage } from '@/pages/StatsPage';
import { VendorsPage } from '@/pages/VendorsPage';
import {
  useGlobalEvents,
  useInitErrorQuery,
  useStatusQuery,
} from '@/state/queries';

export type PageId = 'vendors' | 'models' | 'routes' | 'logs' | 'stats' | 'connect' | 'settings';

interface NavItem {
  id: PageId;
  labelKey: CopyKey;
  icon: ComponentType<{ className?: string }>;
}

const WORKSPACE_ITEMS: NavItem[] = [
  { id: 'vendors', labelKey: 'nav.vendors', icon: Building2 },
  { id: 'models', labelKey: 'nav.models', icon: Cpu },
  { id: 'routes', labelKey: 'nav.routes', icon: RouteIcon },
  { id: 'connect', labelKey: 'nav.connect', icon: PlugZap },
];

const OBSERVABILITY_ITEMS: NavItem[] = [
  { id: 'logs', labelKey: 'nav.logs', icon: ScrollText },
  { id: 'stats', labelKey: 'nav.stats', icon: BarChart3 },
];

const SETTINGS_ITEM: NavItem = { id: 'settings', labelKey: 'nav.settings', icon: Settings2 };

const NAV_ITEMS: NavItem[] = [...WORKSPACE_ITEMS, ...OBSERVABILITY_ITEMS, SETTINGS_ITEM];

function NavButton({
  item,
  active,
  onSelect,
}: {
  item: NavItem;
  active: boolean;
  onSelect: (id: PageId) => void;
}) {
  const Icon = item.icon;
  return (
    <button
      type="button"
      aria-current={active ? 'page' : undefined}
      onClick={() => onSelect(item.id)}
      className={cn(
        'flex h-8 w-full items-center gap-2.5 rounded-[7px] px-2.5 text-sm font-medium transition-colors duration-150 ease-fluid',
        active ? 'bg-accent-solid text-white shadow-control' : 'text-label hover:bg-fill',
        focusRing,
      )}
    >
      <Icon className={cn('size-4 shrink-0', active ? 'opacity-100' : 'opacity-75')} aria-hidden />
      <span className="truncate">{t(item.labelKey)}</span>
    </button>
  );
}

export interface AppProps {
  /** 测试用：指定初始页签。 */
  initialPage?: PageId;
}

export function App({ initialPage = 'vendors' }: AppProps) {
  const [page, setPage] = useState<PageId>(initialPage);
  const [focusPortSignal, setFocusPortSignal] = useState(0);
  const [scrolled, setScrolled] = useState(false);
  const statusQuery = useStatusQuery();
  const initQuery = useInitErrorQuery();
  useGlobalEvents();
  const systemTheme = useSystemTheme();
  const themePreference = useThemePreference();
  const theme = themePreference === 'system' ? systemTheme : themePreference;

  // 应用主题（浅色 / 深色 / 跟随系统），并启用 / 同步系统级窗口材质：
  // Windows 11 用 Acrylic，macOS 用「窗口后方模糊」；不支持原生材质时
  // 自动保留不透明 CSS 毛玻璃。
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    let cancelled = false;
    void enableNativeGlass(theme, themePreference === 'system').then((supported) => {
      if (!cancelled) document.documentElement.classList.toggle('native-glass', supported);
    });
    return () => {
      cancelled = true;
    };
  }, [theme, themePreference]);

  const queryErr = statusQuery.error ? toCommandError(statusQuery.error) : null;
  const initError = initQuery.data ?? null;
  const startupError =
    statusQuery.data?.error ??
    initError?.message ??
    (queryErr && queryErr.code !== 'service_starting' ? queryErr.message : null);

  const activeLabelKey: CopyKey = NAV_ITEMS.find((item) => item.id === page)?.labelKey ?? 'nav.vendors';

  return (
    <TooltipProvider>
      <div className="app-window-bg flex h-full min-h-0 text-label">
        <aside className="material-sidebar flex w-[232px] shrink-0 flex-col border-r border-separator max-[980px]:w-[200px]">
          {/* 顶部拖动条：Windows 上放自绘红绿灯；macOS 上 WindowControls 不渲染，
              这一条留空作为系统原生红绿灯的预留区（约 80×28pt），不放可交互元素。 */}
          <div data-tauri-drag-region="" className="flex h-12 shrink-0 items-center pl-3 pr-2">
            <WindowControls />
            <div data-tauri-drag-region="" className="h-full min-w-0 flex-1" aria-hidden />
          </div>

          <div className="flex items-center gap-2.5 px-4 pb-3 pt-1">
            <div className="flex size-7 shrink-0 items-center justify-center rounded-[7px] bg-brand text-window shadow-control">
              <Waypoints className="size-4" aria-hidden />
            </div>
            <div className="min-w-0">
              <p className="truncate text-sm font-semibold leading-tight text-label">{t('app.name')}</p>
              <p className="truncate text-xs leading-tight text-label-2">{t('app.subtitle')}</p>
            </div>
          </div>

          <nav aria-label={t('nav.label')} className="flex min-h-0 flex-1 flex-col px-2 pt-1">
            <p className="px-2.5 pb-1 pt-2 text-xs font-medium text-label-2">{t('nav.workspace')}</p>
            <div className="space-y-0.5">
              {WORKSPACE_ITEMS.map((item) => (
                <NavButton key={item.id} item={item} active={item.id === page} onSelect={setPage} />
              ))}
            </div>

            <p className="px-2.5 pb-1 pt-4 text-xs font-medium text-label-2">{t('nav.observability')}</p>
            <div className="space-y-0.5">
              {OBSERVABILITY_ITEMS.map((item) => (
                <NavButton key={item.id} item={item} active={item.id === page} onSelect={setPage} />
              ))}
            </div>

            <div className="min-h-4 flex-1" />
            <div className="border-t border-separator pt-2">
              <NavButton item={SETTINGS_ITEM} active={SETTINGS_ITEM.id === page} onSelect={setPage} />
            </div>
          </nav>

          <p className="flex items-start gap-1 px-3 pb-3 pt-2 text-xs leading-snug text-label-2">
            <LockKeyhole className="mt-0.5 size-3.5 shrink-0" aria-hidden />
            <span>所有配置与日志只保存在本机</span>
          </p>
        </aside>

        <div className="app-content-surface flex min-w-0 flex-1 flex-col overflow-hidden">
          <div
            className="app-content-scroll flex min-h-0 flex-1 flex-col overflow-y-auto"
            data-scrolled={scrolled ? 'true' : undefined}
            onScroll={(event) => setScrolled(event.currentTarget.scrollTop > 2)}
          >
            <WindowToolbar title={t(activeLabelKey)} />
            {startupError ? (
              <div className="mx-auto w-full max-w-[1120px] px-7 pt-4 max-[980px]:px-5">
                <ServerErrorBanner
                  error={startupError}
                  onFixPort={() => {
                    setPage('settings');
                    setFocusPortSignal((value) => value + 1);
                  }}
                />
              </div>
            ) : null}
            <main
              key={page}
              className="animate-page-in mx-auto w-full min-w-0 max-w-[1120px] flex-1 px-7 py-6 max-[980px]:px-5"
            >
              {page === 'vendors' ? <VendorsPage /> : null}
              {page === 'models' ? <ModelsPage /> : null}
              {page === 'routes' ? <RoutesPage /> : null}
              {page === 'logs' ? <LogsPage /> : null}
              {page === 'stats' ? <StatsPage /> : null}
              {page === 'connect' ? <ConnectPage /> : null}
              {page === 'settings' ? <SettingsPage focusPortSignal={focusPortSignal} /> : null}
            </main>
          </div>
        </div>
      </div>
      <EditContextMenu />
    </TooltipProvider>
  );
}
