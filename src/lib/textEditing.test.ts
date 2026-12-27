import { createElement, useState, type ChangeEvent } from 'react';
import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  canCopyText,
  canCutText,
  canPasteText,
  copySelection,
  cutSelection,
  getSelectedText,
  getTextSelection,
  hasTextSelection,
  pasteIntoControl,
  selectAllText,
} from './textEditing';

const clipboard = vi.hoisted(() => ({
  copyToClipboard: vi.fn(),
  readClipboardText: vi.fn(),
}));

vi.mock('@/lib/clipboard', () => clipboard);

beforeEach(() => {
  clipboard.copyToClipboard.mockReset().mockResolvedValue(undefined);
  clipboard.readClipboardText.mockReset().mockResolvedValue('');
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    writable: true,
    value: vi.fn(() => false),
  });
});

afterEach(() => {
  document.body.innerHTML = '';
});

function makeInput(value: string, type = 'text'): HTMLInputElement {
  const input = document.createElement('input');
  input.type = type;
  input.value = value;
  document.body.appendChild(input);
  return input;
}

describe('textEditing 选区与剪贴板操作', () => {
  it('读取选区并复制所选文本', async () => {
    const input = makeInput('hello world');
    input.setSelectionRange(0, 5);

    expect(getTextSelection(input)).toEqual({ start: 0, end: 5 });
    expect(hasTextSelection(input)).toBe(true);
    expect(getSelectedText(input)).toBe('hello');
    expect(canCopyText(input)).toBe(true);
    expect(canCutText(input)).toBe(true);
    expect(canPasteText(input)).toBe(true);

    await expect(copySelection(input)).resolves.toBe(true);
    expect(clipboard.copyToClipboard).toHaveBeenCalledWith('hello');
  });

  it('剪切复制所选文本并移除选区', async () => {
    const input = makeInput('hello world');
    input.setSelectionRange(6, 11);

    await expect(cutSelection(input)).resolves.toBe(true);
    expect(clipboard.copyToClipboard).toHaveBeenCalledWith('world');
    expect(input.value).toBe('hello ');
    expect(input.selectionStart).toBe(6);
  });

  it('复制失败时不修改输入框内容', async () => {
    const input = makeInput('hello world');
    input.setSelectionRange(0, 5);
    clipboard.copyToClipboard.mockRejectedValueOnce(new Error('clipboard denied'));

    await expect(cutSelection(input)).rejects.toThrow('clipboard denied');
    expect(input.value).toBe('hello world');
  });

  it('只读控件可复制与全选，但不能剪切或粘贴', async () => {
    const input = makeInput('readonly');
    input.readOnly = true;
    input.setSelectionRange(0, 4);

    expect(canCopyText(input)).toBe(true);
    expect(canCutText(input)).toBe(false);
    expect(canPasteText(input)).toBe(false);

    await expect(copySelection(input)).resolves.toBe(true);
    await expect(cutSelection(input)).resolves.toBe(false);
    await expect(pasteIntoControl(input)).resolves.toBe(false);
    expect(clipboard.readClipboardText).not.toHaveBeenCalled();
    expect(input.value).toBe('readonly');

    selectAllText(input);
    expect(input.selectionStart).toBe(0);
    expect(input.selectionEnd).toBe('readonly'.length);
  });

  it('粘贴替换选区并遵守 maxLength', async () => {
    const input = makeInput('hello world');
    input.setSelectionRange(6, 11);
    clipboard.readClipboardText.mockResolvedValue('there');

    await expect(pasteIntoControl(input)).resolves.toBe(true);
    expect(input.value).toBe('hello there');
    expect(input.selectionStart).toBe('hello there'.length);

    const limited = makeInput('abc');
    limited.maxLength = 8;
    limited.setSelectionRange(3, 3);
    clipboard.readClipboardText.mockResolvedValue('defghij');
    await expect(pasteIntoControl(limited)).resolves.toBe(true);
    expect(limited.value).toBe('abcdefgh');
  });

  it('数字输入按整个值复制、粘贴与剪切', async () => {
    const number = makeInput('7788', 'number');
    expect(getSelectedText(number)).toBe('7788');
    await expect(copySelection(number)).resolves.toBe(true);
    expect(clipboard.copyToClipboard).toHaveBeenCalledWith('7788');

    clipboard.readClipboardText.mockResolvedValue('8899');
    await expect(pasteIntoControl(number)).resolves.toBe(true);
    expect(number.value).toBe('8899');

    await expect(cutSelection(number)).resolves.toBe(true);
    expect(number.value).toBe('');
  });

  it('空剪贴板与空选区不会改动输入框', async () => {
    const input = makeInput('abc');
    input.setSelectionRange(1, 1);
    expect(canCopyText(input)).toBe(false);
    await expect(copySelection(input)).resolves.toBe(false);
    await expect(cutSelection(input)).resolves.toBe(false);

    clipboard.readClipboardText.mockResolvedValue('');
    await expect(pasteIntoControl(input)).resolves.toBe(false);
    expect(input.value).toBe('abc');
  });

  it('操作后通过 input 事件同步 React 受控值', async () => {
    const onValue = vi.fn();
    function ControlledInput() {
      const [value, setValue] = useState('hello world');
      return createElement('input', {
        'aria-label': '受控输入',
        value,
        onChange: (event: ChangeEvent<HTMLInputElement>) => {
          setValue(event.target.value);
          onValue(event.target.value);
        },
      });
    }

    render(createElement(ControlledInput));
    const input = screen.getByLabelText('受控输入') as HTMLInputElement;
    input.focus();
    input.setSelectionRange(0, 5);

    await act(async () => {
      await cutSelection(input);
    });
    expect(onValue).toHaveBeenCalledWith(' world');
    expect(input.value).toBe(' world');

    clipboard.readClipboardText.mockResolvedValue('hi');
    input.setSelectionRange(0, 0);
    await act(async () => {
      await pasteIntoControl(input);
    });
    expect(onValue).toHaveBeenLastCalledWith('hi world');
    expect(input.value).toBe('hi world');
  });
});
