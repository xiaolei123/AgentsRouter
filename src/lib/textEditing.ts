// 输入框右键编辑菜单的文本操作：选区读取、剪切 / 复制 / 粘贴 / 全选。
// 受控输入通过原生 value setter + input 事件同步到 React 状态。
import { copyToClipboard, readClipboardText } from '@/lib/clipboard';

export type TextControl = HTMLInputElement | HTMLTextAreaElement;

export interface TextSelection {
  start: number;
  end: number;
}

function isWholeValueControl(control: TextControl): boolean {
  return control instanceof HTMLInputElement && control.type === 'number';
}

/** 控件可写入（未禁用且非只读）。 */
export function isTextControlWritable(control: TextControl): boolean {
  return !control.disabled && !control.readOnly;
}

/** 当前选区；数字输入没有部分选区 API，按整个值处理。 */
export function getTextSelection(control: TextControl): TextSelection {
  const length = control.value.length;
  if (isWholeValueControl(control)) return { start: 0, end: length };
  const start = control.selectionStart ?? length;
  const end = control.selectionEnd ?? start;
  return {
    start: Math.max(0, Math.min(start, length)),
    end: Math.max(0, Math.min(end, length)),
  };
}

export function hasTextSelection(control: TextControl): boolean {
  const selection = getTextSelection(control);
  return selection.end > selection.start;
}

export function getSelectedText(control: TextControl): string {
  const selection = getTextSelection(control);
  return control.value.slice(selection.start, selection.end);
}

export function canCutText(control: TextControl): boolean {
  return isTextControlWritable(control) && hasTextSelection(control);
}

export function canCopyText(control: TextControl): boolean {
  return hasTextSelection(control);
}

export function canPasteText(control: TextControl): boolean {
  return isTextControlWritable(control);
}

/** 聚焦并恢复指定选区（数字输入无法设置部分选区，只聚焦）。 */
export function restoreTextSelection(control: TextControl, selection: TextSelection): void {
  control.focus();
  if (isWholeValueControl(control)) return;
  try {
    control.setSelectionRange(selection.start, selection.end);
  } catch {
    // 某些输入类型不支持 setSelectionRange，忽略即可。
  }
}

function clampInsertText(control: TextControl, selection: TextSelection, text: string): string {
  if (control.maxLength < 0) return text;
  const available = control.maxLength - control.value.length + (selection.end - selection.start);
  if (available <= 0) return '';
  return text.slice(0, available);
}

function setNativeValue(control: TextControl, value: string): void {
  const prototype = control instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(prototype, 'value')?.set;
  if (setter) setter.call(control, value);
  else control.value = value;
}

function replaceSelection(control: TextControl, selection: TextSelection, text: string): void {
  const next = control.value.slice(0, selection.start) + text + control.value.slice(selection.end);
  const caret = selection.start + text.length;
  setNativeValue(control, next);
  control.focus();
  if (!isWholeValueControl(control)) {
    try {
      control.setSelectionRange(caret, caret);
    } catch {
      // 忽略不支持选区设置的输入类型。
    }
  }
  control.dispatchEvent(new Event('input', { bubbles: true }));
}

function execInsertText(control: TextControl, text: string): boolean {
  if (typeof document.execCommand !== 'function') return false;
  try {
    control.focus();
    return document.execCommand('insertText', false, text);
  } catch {
    return false;
  }
}

function execDeleteSelection(control: TextControl): boolean {
  if (typeof document.execCommand !== 'function') return false;
  try {
    control.focus();
    return document.execCommand('delete');
  } catch {
    return false;
  }
}

export async function copySelection(control: TextControl): Promise<boolean> {
  const text = getSelectedText(control);
  if (!text) return false;
  await copyToClipboard(text);
  return true;
}

export async function cutSelection(control: TextControl): Promise<boolean> {
  if (!canCutText(control)) return false;
  const selection = getTextSelection(control);
  const text = control.value.slice(selection.start, selection.end);
  if (!text) return false;
  await copyToClipboard(text);
  if (!isWholeValueControl(control)) {
    restoreTextSelection(control, selection);
    if (execDeleteSelection(control)) return true;
  }
  replaceSelection(control, selection, '');
  return true;
}

export async function pasteIntoControl(control: TextControl): Promise<boolean> {
  if (!isTextControlWritable(control)) return false;
  const text = await readClipboardText();
  if (!text) return false;
  const selection = getTextSelection(control);
  const insertion = clampInsertText(control, selection, text);
  if (!insertion) return false;
  restoreTextSelection(control, selection);
  if (!isWholeValueControl(control) && execInsertText(control, insertion)) return true;
  replaceSelection(control, selection, insertion);
  return true;
}

export function selectAllText(control: TextControl): void {
  control.focus();
  control.select();
}
