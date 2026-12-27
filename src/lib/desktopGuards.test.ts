import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  installDesktopGuards,
  isBlockedBrowserShortcut,
  isEditableTextTarget,
  isSelectableTarget,
  registerEditContextMenuHandler,
} from './desktopGuards';

vi.mock('@/lib/shell', () => ({ runningInShell: () => true }));

let dispose: () => void;

beforeEach(() => {
  dispose = installDesktopGuards();
});

afterEach(() => {
  dispose();
  registerEditContextMenuHandler(null);
  document.body.innerHTML = '';
});

function append<T extends HTMLElement>(element: T): T {
  document.body.appendChild(element);
  return element;
}

function pressKey(target: EventTarget, init: KeyboardEventInit): KeyboardEvent {
  const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  return event;
}

function makeRect(left: number, bottom: number): DOMRect {
  return {
    x: left,
    y: bottom - 28,
    left,
    top: bottom - 28,
    right: left + 100,
    bottom,
    width: 100,
    height: 28,
    toJSON: () => ({}),
  };
}

function dragEvent(type: string, types: string[]): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'dataTransfer', { value: { types } });
  return event;
}

describe('desktopGuards 判定函数', () => {
  it('识别文本输入控件并排除非文本类型与禁用控件', () => {
    const text = document.createElement('input');
    const textarea = document.createElement('textarea');
    const checkbox = document.createElement('input');
    checkbox.type = 'checkbox';
    const disabled = document.createElement('input');
    disabled.disabled = true;

    expect(isEditableTextTarget(text)).toBe(true);
    expect(isEditableTextTarget(textarea)).toBe(true);
    expect(isEditableTextTarget(checkbox)).toBe(false);
    expect(isEditableTextTarget(disabled)).toBe(false);
    expect(isEditableTextTarget(document.body)).toBe(false);
  });

  it('只允许输入控件与 select-text 区域开始选择', () => {
    const input = document.createElement('input');
    const allowed = document.createElement('div');
    allowed.className = 'select-text';
    const child = document.createElement('span');
    allowed.appendChild(child);
    const denied = document.createElement('div');

    expect(isSelectableTarget(input)).toBe(true);
    expect(isSelectableTarget(child)).toBe(true);
    expect(isSelectableTarget(denied)).toBe(false);
  });

  it('浏览器快捷键被识别，输入编辑快捷键放行', () => {
    const base = { ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
    expect(isBlockedBrowserShortcut({ ...base, key: 'F5', code: 'F5' })).toBe(true);
    expect(isBlockedBrowserShortcut({ ...base, key: 'F12', code: 'F12' })).toBe(true);
    expect(isBlockedBrowserShortcut({ ...base, key: 'r', code: 'KeyR', ctrlKey: true })).toBe(true);
    expect(isBlockedBrowserShortcut({ ...base, key: 'i', code: 'KeyI', ctrlKey: true, shiftKey: true })).toBe(true);
    expect(isBlockedBrowserShortcut({ ...base, key: 'ArrowLeft', code: 'ArrowLeft', altKey: true })).toBe(true);

    const input = document.createElement('input');
    expect(isBlockedBrowserShortcut({ ...base, key: 'a', code: 'KeyA', ctrlKey: true, target: input })).toBe(false);
    expect(isBlockedBrowserShortcut({ ...base, key: 'c', code: 'KeyC', ctrlKey: true, target: input })).toBe(false);
    expect(isBlockedBrowserShortcut({ ...base, key: 'a', code: 'KeyA', ctrlKey: true, target: document.body })).toBe(true);
  });
});

describe('desktopGuards 全局拦截', () => {
  it('拦截浏览器快捷键，但输入框内 Ctrl+A 与编辑快捷键正常', () => {
    const input = append(document.createElement('input'));
    const f5 = pressKey(input, { key: 'F5', code: 'F5' });
    expect(f5.defaultPrevented).toBe(true);
    const reload = pressKey(input, { key: 'r', code: 'KeyR', ctrlKey: true });
    expect(reload.defaultPrevented).toBe(true);
    const find = pressKey(input, { key: 'f', code: 'KeyF', ctrlKey: true });
    expect(find.defaultPrevented).toBe(true);

    const selectAll = pressKey(input, { key: 'a', code: 'KeyA', ctrlKey: true });
    expect(selectAll.defaultPrevented).toBe(false);
    const copy = pressKey(input, { key: 'c', code: 'KeyC', ctrlKey: true });
    expect(copy.defaultPrevented).toBe(false);

    const bodySelectAll = pressKey(document.body, { key: 'a', code: 'KeyA', ctrlKey: true });
    expect(bodySelectAll.defaultPrevented).toBe(true);
  });

  it('拦截 Ctrl+滚轮，普通滚轮放行', () => {
    const zoom = new WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: true });
    document.body.dispatchEvent(zoom);
    expect(zoom.defaultPrevented).toBe(true);

    const scroll = new WheelEvent('wheel', { bubbles: true, cancelable: true, ctrlKey: false });
    document.body.dispatchEvent(scroll);
    expect(scroll.defaultPrevented).toBe(false);
  });

  it('右键阻止原生菜单，可编辑输入框触发回调', () => {
    const handler = vi.fn();
    registerEditContextMenuHandler(handler);
    const input = append(document.createElement('input'));

    const event = new MouseEvent('contextmenu', {
      bubbles: true,
      cancelable: true,
      clientX: 42,
      clientY: 24,
    });
    input.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(handler).toHaveBeenCalledWith({ target: input, x: 42, y: 24 });
  });

  it('键盘触发右键时以输入框左下角为落点，非输入区不触发回调', () => {
    const handler = vi.fn();
    registerEditContextMenuHandler(handler);
    const input = append(document.createElement('input'));
    input.getBoundingClientRect = () => makeRect(30, 58);

    const keyboardMenu = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    input.dispatchEvent(keyboardMenu);
    expect(keyboardMenu.defaultPrevented).toBe(true);
    expect(handler).toHaveBeenCalledWith({ target: input, x: 30, y: 58 });

    handler.mockClear();
    const button = append(document.createElement('button'));
    const other = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 5, clientY: 5 });
    button.dispatchEvent(other);
    expect(other.defaultPrevented).toBe(true);
    expect(handler).not.toHaveBeenCalled();

    const disabled = append(document.createElement('input'));
    disabled.disabled = true;
    const disabledEvent = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
    disabled.dispatchEvent(disabledEvent);
    expect(handler).not.toHaveBeenCalled();
  });

  it('阻止文件与链接拖放，普通文本拖放放行', () => {
    const fileDrag = dragEvent('dragover', ['Files']);
    document.body.dispatchEvent(fileDrag);
    expect(fileDrag.defaultPrevented).toBe(true);

    const linkDrop = dragEvent('drop', ['text/uri-list']);
    document.body.dispatchEvent(linkDrop);
    expect(linkDrop.defaultPrevented).toBe(true);

    const textDrop = dragEvent('drop', ['text/plain']);
    document.body.dispatchEvent(textDrop);
    expect(textDrop.defaultPrevented).toBe(false);
  });

  it('阻止鼠标侧键与不可选区域的 selectstart', () => {
    const back = new MouseEvent('mouseup', { bubbles: true, cancelable: true, button: 3 });
    document.body.dispatchEvent(back);
    expect(back.defaultPrevented).toBe(true);

    const normal = new MouseEvent('mouseup', { bubbles: true, cancelable: true, button: 0 });
    document.body.dispatchEvent(normal);
    expect(normal.defaultPrevented).toBe(false);

    const aux = new MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 4 });
    document.body.dispatchEvent(aux);
    expect(aux.defaultPrevented).toBe(true);

    const denied = append(document.createElement('div'));
    const deniedStart = new Event('selectstart', { bubbles: true, cancelable: true });
    denied.dispatchEvent(deniedStart);
    expect(deniedStart.defaultPrevented).toBe(true);

    const allowed = append(document.createElement('div'));
    allowed.className = 'select-text';
    const allowedStart = new Event('selectstart', { bubbles: true, cancelable: true });
    allowed.dispatchEvent(allowedStart);
    expect(allowedStart.defaultPrevented).toBe(false);
  });
});
