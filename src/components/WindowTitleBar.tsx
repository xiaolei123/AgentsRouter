import { useEffect, useState, type ReactNode } from 'react';
import { Maximize2, Minimize2, Minus, X } from 'lucide-react';
import { ServiceStatusPill } from '@/components/ServiceStatusPill';
import { cn, focusRing } from '@/lib/cn';
import { isMacOS } from '@/lib/window';
import {
  closeWindow,
  isWindowMaximized,
  minimizeWindow,
  onWindowResized,
  toggleMaximizeWindow,
} from '@/lib/window';

export interface WindowControlsProps {
  /** 平台覆盖；缺省按运行环境自动判定（macOS 使用系统红绿灯，测试可注入）。 */
  platform?: 'macos' | 'default';
}

interface TrafficLightProps {
  label: string;
  /** 圆点底色。 */
  colorClass: string;
  /** 悬停符号颜色。 */
  glyphClass: string;
  onClick: () => void | Promise<void>;
  children: ReactNode;
}

function TrafficLight({ label, colorClass, glyphClass, onClick, children }: TrafficLightProps) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={() => void onClick()}
      className={cn('group flex size-5 items-center justify-center rounded-full', focusRing)}
    >
      <span
        className={cn(
          'flex size-3 items-center justify-center rounded-full border border-black/10 shadow-[inset_0_1px_0_rgba(255,255,255,0.25)] transition-[filter] duration-100 group-hover:brightness-95 group-active:brightness-90',
          colorClass,
          glyphClass,
        )}
      >
        <span className="opacity-0 transition-opacity duration-100 group-hover:opacity-85 group-focus-visible:opacity-85">
          {children}
        </span>
      </span>
    </button>
  );
}

/** 左上角窗口控制点：Windows 渲染 macOS 风格自绘红绿灯；macOS 交给系统原生红绿灯。 */
export function WindowControls({ platform }: WindowControlsProps = {}) {
  const [maximized, setMaximized] = useState(false);
  const showControls = (platform ?? (isMacOS() ? 'macos' : 'default')) === 'default';

  useEffect(() => {
    if (!showControls) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    const sync = () => {
      void isWindowMaximized().then((value) => {
        if (active) setMaximized(value);
      });
    };

    sync();
    void onWindowResized(sync).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });
    // 浏览器预览或外壳事件未覆盖时，窗口 resize 也能同步放大 / 还原状态。
    window.addEventListener('resize', sync);

    return () => {
      active = false;
      unlisten?.();
      window.removeEventListener('resize', sync);
    };
  }, [showControls]);

  if (!showControls) return null;

  const handleToggleMaximize = async () => {
    await toggleMaximizeWindow();
    setMaximized(await isWindowMaximized());
  };

  const zoomLabel = maximized ? '还原窗口' : '放大窗口';

  return (
    <div className="flex items-center">
      <TrafficLight
        label="关闭窗口"
        colorClass="bg-[#ff5f57]"
        glyphClass="text-[#5c0000]"
        onClick={closeWindow}
      >
        <X className="size-2" strokeWidth={3} aria-hidden />
      </TrafficLight>
      <TrafficLight
        label="最小化窗口"
        colorClass="bg-[#febc2e]"
        glyphClass="text-[#6b4200]"
        onClick={minimizeWindow}
      >
        <Minus className="size-2" strokeWidth={3} aria-hidden />
      </TrafficLight>
      <TrafficLight
        label={zoomLabel}
        colorClass="bg-[#28c840]"
        glyphClass="text-[#0b5d1e]"
        onClick={handleToggleMaximize}
      >
        {maximized ? (
          <Minimize2 className="size-2" strokeWidth={2.75} aria-hidden />
        ) : (
          <Maximize2 className="size-2" strokeWidth={2.75} aria-hidden />
        )}
      </TrafficLight>
    </div>
  );
}

export interface WindowToolbarProps {
  /** 当前页面名称，作为页面唯一一级标题。 */
  title: string;
}

/**
 * 主区顶栏：粘性毛玻璃 + 当前页标题 + 服务状态。
 *
 * 拖动与双击放大 / 还原由 Tauri 内置的 `data-tauri-drag-region` 处理，
 * 不再额外绑定 JS 双击事件，避免与内置行为叠加造成二次切换。
 */
export function WindowToolbar({ title }: WindowToolbarProps) {
  return (
    <header
      data-tauri-drag-region=""
      className="material-toolbar sticky top-0 z-30 flex h-[52px] shrink-0 items-center border-b border-separator"
    >
      <div
        data-tauri-drag-region=""
        className="mx-auto flex h-full w-full max-w-[1120px] items-center gap-3 px-7 max-[980px]:px-5"
      >
        <h1
          data-tauri-drag-region=""
          className="m-0 min-w-0 truncate text-xl font-semibold tracking-[-0.01em] text-label"
        >
          {title}
        </h1>
        <div data-tauri-drag-region="" className="h-full min-w-0 flex-1" aria-hidden />
        <ServiceStatusPill />
      </div>
    </header>
  );
}
