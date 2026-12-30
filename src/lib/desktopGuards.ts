// 桌面外壳内的浏览器行为拦截：快捷键、缩放、原生右键菜单、拖放导航与文本选择。
// 只在 Tauri 外壳里生效；浏览器预览与 Vitest 不会安装这些监听。
import { runningInShell } from '@/lib/shell';
import { isMacOS } from '@/lib/window';

export type TextInputElement = HTMLInputElement | HTMLTextAreaElement;

export interface EditContextMenuRequest {
  target: TextInputElement;
  x: number;
  y: number;
}

export type EditContextMenuHandler = (request: EditContextMenuRequest) => void;

const NON_TEXT_INPUT_TYPES = new Set([
  'button',
  'checkbox',
  'color',
  'date',
  'datetime-local',
  'file',
  'hidden',
  'image',
  'month',
  'radio',
  'range',
  'reset',
  'submit',
  'time',
  'week',
]);

const BROWSER_SHORTCUT_CODES = new Set(['KeyR', 'KeyF', 'KeyP', 'KeyS', 'KeyU', 'KeyW', 'KeyL', 'KeyO', 'KeyD']);
const BROWSER_SHORTCUT_KEYS = new Set(['r', 'f', 'p', 's', 'u', 'w', 'l', 'o', 'd']);
const DEVTOOLS_CODES = new Set(['KeyI', 'KeyJ', 'KeyC']);
const DEVTOOLS_KEYS = new Set(['i', 'j', 'c']);
const ZOOM_KEYS = new Set(['+', '=', '-', '_', '0']);
const ZOOM_CODES = new Set(['Equal', 'Minus', 'NumpadAdd', 'NumpadSubtract', 'Digit0', 'Numpad0']);

/** 可编辑的文本输入框或文本域（不含禁用控件；只读字段也算，用于放行选择与右键菜单）。 */
export function isEditableTextTarget(target: EventTarget | null): target is TextInputElement {
  if (target instanceof HTMLTextAreaElement) return !target.disabled;
  if (target instanceof HTMLInputElement) {
    return !target.disabled && !NON_TEXT_INPUT_TYPES.has(target.type);
  }
  return false;
}

/** 是否允许在该目标的祖先链上开始文本选择（输入控件或显式标记的可选中内容）。 */
export function isSelectableTarget(target: EventTarget | null): boolean {
  const element = target instanceof Element ? target : target instanceof Node ? target.parentElement : null;
  if (!element) return false;
  return element.closest('input, textarea, [contenteditable="true"], .select-text') !== null;
}

export interface ShortcutEventLike {
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  target?: EventTarget | null;
}

/** 快捷键判定的平台上下文。 */
export interface ShortcutGuardOptions {
  /** 是否运行在 macOS：macOS 上 Cmd+W 是系统「关闭窗口」，放行给原生菜单（关闭到托盘），守卫不得吞掉它。 */
  macOs?: boolean;
}

/** 是否为应拦截的浏览器快捷键；输入框内除浏览器快捷键外的编辑快捷键会放行。 */
export function isBlockedBrowserShortcut(
  event: ShortcutEventLike,
  options: ShortcutGuardOptions = {},
): boolean {
  const key = event.key.toLowerCase();
  const code = event.code ?? '';
  if (event.key === 'F3' || event.key === 'F5' || event.key === 'F12') return true;
  if (event.altKey && !event.ctrlKey && !event.metaKey && (key === 'arrowleft' || key === 'arrowright')) {
    return true;
  }
  if (!(event.ctrlKey || event.metaKey) || event.altKey) return false;

  // macOS：纯 Cmd+W（不带 Ctrl / Shift）等同于点击关闭按钮，由 Tauri 默认菜单的 Close Window
  // 触发 performClose:，走现有的 CloseRequested → 隐藏到托盘；页面一旦 preventDefault 就会把它吞掉。
  if (options.macOs && event.metaKey && !event.ctrlKey && !event.shiftKey && (code === 'KeyW' || key === 'w')) {
    return false;
  }
  if ((code === 'KeyA' || key === 'a') && !event.shiftKey) {
    return !isEditableTextTarget(event.target ?? null);
  }
  if (BROWSER_SHORTCUT_CODES.has(code) || BROWSER_SHORTCUT_KEYS.has(key)) return true;
  if (event.shiftKey && (DEVTOOLS_CODES.has(code) || DEVTOOLS_KEYS.has(key))) return true;
  if (ZOOM_KEYS.has(event.key) || ZOOM_CODES.has(code)) return true;
  return false;
}

let editMenuHandler: EditContextMenuHandler | null = null;

/** 注册可编辑文本控件的右键回调；返回注销函数。 */
export function registerEditContextMenuHandler(handler: EditContextMenuHandler | null): () => void {
  editMenuHandler = handler;
  return () => {
    if (editMenuHandler === handler) editMenuHandler = null;
  };
}

function contextMenuPosition(target: TextInputElement, clientX: number, clientY: number) {
  if (clientX !== 0 || clientY !== 0) return { x: clientX, y: clientY };
  const rect = target.getBoundingClientRect();
  return { x: rect.left, y: rect.bottom };
}

function hasDragPayload(event: DragEvent): boolean {
  const types = Array.from(event.dataTransfer?.types ?? []);
  return types.includes('Files') || types.includes('text/uri-list');
}

/** 在 Tauri 外壳内安装全局防护；不在外壳内时不做任何事。返回清理函数。 */
export function installDesktopGuards(): () => void {
  if (!runningInShell()) return () => {};

  const onKeyDown = (event: KeyboardEvent) => {
    if (!isBlockedBrowserShortcut(event, { macOs: isMacOS() })) return;
    event.preventDefault();
    event.stopPropagation();
  };

  const onWheel = (event: WheelEvent) => {
    if (event.ctrlKey) event.preventDefault();
  };

  const onContextMenu = (event: MouseEvent) => {
    // 任何区域都不出现浏览器原生右键菜单；输入框改由应用内菜单接管。
    event.preventDefault();
    if (!isEditableTextTarget(event.target)) return;
    if (!editMenuHandler) return;
    editMenuHandler({ target: event.target, ...contextMenuPosition(event.target, event.clientX, event.clientY) });
  };

  const onDrag = (event: DragEvent) => {
    if (hasDragPayload(event)) event.preventDefault();
  };

  const onMouseButton = (event: MouseEvent) => {
    if (event.button === 3 || event.button === 4) event.preventDefault();
  };

  const onSelectStart = (event: Event) => {
    if (!isSelectableTarget(event.target)) event.preventDefault();
  };

  window.addEventListener('keydown', onKeyDown, true);
  window.addEventListener('wheel', onWheel, { capture: true, passive: false });
  window.addEventListener('contextmenu', onContextMenu, true);
  window.addEventListener('dragover', onDrag, true);
  window.addEventListener('drop', onDrag, true);
  window.addEventListener('mouseup', onMouseButton, true);
  window.addEventListener('auxclick', onMouseButton, true);
  document.addEventListener('selectstart', onSelectStart, true);

  return () => {
    window.removeEventListener('keydown', onKeyDown, true);
    window.removeEventListener('wheel', onWheel, true);
    window.removeEventListener('contextmenu', onContextMenu, true);
    window.removeEventListener('dragover', onDrag, true);
    window.removeEventListener('drop', onDrag, true);
    window.removeEventListener('mouseup', onMouseButton, true);
    window.removeEventListener('auxclick', onMouseButton, true);
    document.removeEventListener('selectstart', onSelectStart, true);
  };
}
