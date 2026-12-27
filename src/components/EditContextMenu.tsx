import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { t, type CopyKey } from '@/i18n/zh';
import { cn } from '@/lib/cn';
import {
  registerEditContextMenuHandler,
  type EditContextMenuRequest,
  type TextInputElement,
} from '@/lib/desktopGuards';
import {
  copySelection,
  cutSelection,
  getTextSelection,
  pasteIntoControl,
  restoreTextSelection,
  selectAllText,
  type TextSelection,
} from '@/lib/textEditing';

type EditAction = 'cut' | 'copy' | 'paste' | 'selectAll';

interface MenuItem {
  id: EditAction;
  labelKey: CopyKey;
  disabled: boolean;
}

interface OpenMenu {
  target: TextInputElement;
  x: number;
  y: number;
  selection: TextSelection;
}

const VIEWPORT_MARGIN = 8;
const FALLBACK_MENU_WIDTH = 176;
const FALLBACK_MENU_HEIGHT = 148;

/** 可编辑输入框的应用内右键菜单（替代浏览器原生菜单）。 */
export function EditContextMenu() {
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const [activeIndex, setActiveIndex] = useState(-1);
  const menuElementRef = useRef<HTMLDivElement | null>(null);
  const menuRef = useRef<OpenMenu | null>(null);

  const closeMenu = useCallback((restoreFocus: boolean) => {
    const current = menuRef.current;
    menuRef.current = null;
    setMenu(null);
    setActiveIndex(-1);
    if (restoreFocus && current?.target.isConnected) {
      current.target.focus();
    }
  }, []);

  const openMenu = useCallback((request: EditContextMenuRequest) => {
    const next: OpenMenu = { ...request, selection: getTextSelection(request.target) };
    menuRef.current = next;
    setMenu(next);
    setActiveIndex(-1);
  }, []);

  useEffect(() => registerEditContextMenuHandler((request) => openMenu(request)), [openMenu]);

  const items = useMemo<MenuItem[]>(() => {
    if (!menu) return [];
    const writable = !menu.target.disabled && !menu.target.readOnly;
    const selected = menu.selection.end > menu.selection.start;
    return [
      { id: 'cut', labelKey: 'editMenu.cut', disabled: !writable || !selected },
      { id: 'copy', labelKey: 'editMenu.copy', disabled: !selected },
      { id: 'paste', labelKey: 'editMenu.paste', disabled: !writable },
      { id: 'selectAll', labelKey: 'editMenu.selectAll', disabled: false },
    ];
  }, [menu]);

  const runAction = useCallback(
    async (action: EditAction) => {
      const current = menuRef.current;
      if (!current) return;
      const { target, selection } = current;
      try {
        if (!target.isConnected) return;
        if (action === 'selectAll') {
          selectAllText(target);
        } else {
          restoreTextSelection(target, selection);
          if (action === 'copy') await copySelection(target);
          else if (action === 'cut') await cutSelection(target);
          else await pasteIntoControl(target);
        }
      } catch {
        // 剪贴板不可用时保持输入内容不变。
      } finally {
        closeMenu(true);
      }
    },
    [closeMenu],
  );

  useLayoutEffect(() => {
    const element = menuElementRef.current;
    if (!menu || !element) return;
    const rect = element.getBoundingClientRect();
    const width = rect.width || FALLBACK_MENU_WIDTH;
    const height = rect.height || FALLBACK_MENU_HEIGHT;
    const viewportWidth = window.innerWidth || 1024;
    const viewportHeight = window.innerHeight || 768;
    const maxLeft = Math.max(VIEWPORT_MARGIN, viewportWidth - width - VIEWPORT_MARGIN);
    const maxTop = Math.max(VIEWPORT_MARGIN, viewportHeight - height - VIEWPORT_MARGIN);
    element.style.left = `${Math.min(Math.max(VIEWPORT_MARGIN, menu.x), maxLeft)}px`;
    element.style.top = `${Math.min(Math.max(VIEWPORT_MARGIN, menu.y), maxTop)}px`;
  }, [menu, activeIndex]);

  useEffect(() => {
    if (!menu) return;

    const onOutsidePointer = (event: MouseEvent) => {
      const element = menuElementRef.current;
      if (element?.contains(event.target as Node)) return;
      closeMenu(false);
    };
    const onDismiss = () => closeMenu(false);
    const onMenuPointerDown = (event: Event) => {
      const element = menuElementRef.current;
      if (element?.contains(event.target as Node)) {
        // 菜单挂在 body 上（Radix Dialog 之外）：阻止 pointerdown 冒泡到 document，
        // 否则 Radix 会把它当成「点击弹窗外部」而关闭弹窗。mousedown / click 仍放行给 React 菜单项。
        event.stopPropagation();
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        closeMenu(true);
        return;
      }
      if (event.key === 'Tab') {
        closeMenu(false);
        return;
      }
      const enabledIndexes = items
        .map((item, index) => (item.disabled ? -1 : index))
        .filter((index) => index >= 0);
      if (enabledIndexes.length === 0) return;
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp' || event.key === 'Home' || event.key === 'End') {
        event.preventDefault();
        event.stopPropagation();
        if (event.key === 'Home') {
          setActiveIndex(enabledIndexes[0] ?? -1);
        } else if (event.key === 'End') {
          setActiveIndex(enabledIndexes[enabledIndexes.length - 1] ?? -1);
        } else {
          const currentPosition = enabledIndexes.indexOf(activeIndex);
          const nextPosition =
            event.key === 'ArrowDown'
              ? currentPosition < 0
                ? 0
                : (currentPosition + 1) % enabledIndexes.length
              : currentPosition < 0
                ? enabledIndexes.length - 1
                : (currentPosition - 1 + enabledIndexes.length) % enabledIndexes.length;
          setActiveIndex(enabledIndexes[nextPosition] ?? -1);
        }
        return;
      }
      if (event.key === 'Enter' || event.key === ' ') {
        const activeItem = activeIndex >= 0 ? items[activeIndex] : undefined;
        if (!activeItem || activeItem.disabled) return;
        event.preventDefault();
        event.stopPropagation();
        void runAction(activeItem.id);
      }
    };

    window.addEventListener('mousedown', onOutsidePointer, true);
    window.addEventListener('pointerdown', onOutsidePointer, true);
    window.addEventListener('pointerdown', onMenuPointerDown, true);
    window.addEventListener('scroll', onDismiss, true);
    window.addEventListener('resize', onDismiss);
    window.addEventListener('blur', onDismiss);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('mousedown', onOutsidePointer, true);
      window.removeEventListener('pointerdown', onOutsidePointer, true);
      window.removeEventListener('pointerdown', onMenuPointerDown, true);
      window.removeEventListener('scroll', onDismiss, true);
      window.removeEventListener('resize', onDismiss);
      window.removeEventListener('blur', onDismiss);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [menu, items, activeIndex, runAction, closeMenu]);

  if (!menu) return null;

  return createPortal(
    <div
      ref={menuElementRef}
      role="menu"
      aria-label={t('editMenu.label')}
      className="material-float pointer-events-auto fixed z-[60] min-w-[9rem] overflow-hidden rounded-[10px] border border-separator p-1 text-label shadow-float"
      style={{ left: menu.x, top: menu.y, pointerEvents: 'auto' }}
      onMouseDown={(event) => event.preventDefault()}
      onContextMenu={(event) => event.preventDefault()}
    >
      {items.map((item, index) => {
        const active = index === activeIndex;
        return (
          <button
            key={item.id}
            type="button"
            role="menuitem"
            tabIndex={-1}
            aria-disabled={item.disabled || undefined}
            data-active={active ? 'true' : undefined}
            className={cn(
              'relative flex h-7 w-full select-none items-center rounded-[6px] px-2 text-left text-sm outline-none',
              item.disabled ? 'cursor-default opacity-40' : 'cursor-pointer',
              active && 'bg-accent-solid text-white',
            )}
            onMouseEnter={() => {
              if (!item.disabled) setActiveIndex(index);
            }}
            onClick={() => {
              if (!item.disabled) void runAction(item.id);
            }}
          >
            {t(item.labelKey)}
          </button>
        );
      })}
    </div>,
    document.body,
  );
}
