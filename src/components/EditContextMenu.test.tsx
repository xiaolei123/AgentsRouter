import { useState, type ChangeEvent } from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { installDesktopGuards } from '@/lib/desktopGuards';
import { Dialog, DialogContent, DialogHeader } from '@/components/ui/Dialog';
import { EditContextMenu } from './EditContextMenu';

vi.mock('@/lib/shell', () => ({ runningInShell: () => true }));

const clipboard = vi.hoisted(() => ({
  copyToClipboard: vi.fn(),
  readClipboardText: vi.fn(),
}));
vi.mock('@/lib/clipboard', () => clipboard);

let dispose: () => void;
const initialInnerWidth = window.innerWidth;
const initialInnerHeight = window.innerHeight;

beforeEach(() => {
  clipboard.copyToClipboard.mockReset().mockResolvedValue(undefined);
  clipboard.readClipboardText.mockReset().mockResolvedValue('');
  dispose = installDesktopGuards();
});

afterEach(() => {
  dispose();
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: initialInnerWidth });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: initialInnerHeight });
});

function openContextMenu(target: Element, x = 24, y = 18): void {
  act(() => {
    target.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x, clientY: y }),
    );
  });
}

function menu(): HTMLElement {
  return screen.getByRole('menu', { name: '编辑' });
}

function item(name: string): HTMLElement {
  return within(menu()).getByRole('menuitem', { name });
}

function ControlledHarness() {
  const [value, setValue] = useState('hello world');
  return (
    <>
      <input
        aria-label="名称"
        value={value}
        onChange={(event: ChangeEvent<HTMLInputElement>) => setValue(event.target.value)}
      />
      <EditContextMenu />
    </>
  );
}

describe('EditContextMenu', () => {
  it('输入框右键显示应用菜单、通过 Portal 渲染，非输入区不弹出菜单', () => {
    render(
      <>
        <input aria-label="名称" defaultValue="hello world" />
        <div>普通区域</div>
        <EditContextMenu />
      </>,
    );
    const input = screen.getByLabelText('名称');
    openContextMenu(input);

    const menuElement = menu();
    expect(menuElement.parentElement).toBe(document.body);
    expect(item('剪切')).toHaveAttribute('aria-disabled', 'true');
    expect(item('复制')).toHaveAttribute('aria-disabled', 'true');
    expect(item('粘贴')).not.toHaveAttribute('aria-disabled');
    expect(item('全选')).not.toHaveAttribute('aria-disabled');

    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    openContextMenu(screen.getByText('普通区域'));
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('有选区时启用剪切与复制，复制写入剪贴板并关闭菜单', async () => {
    const user = userEvent.setup();
    render(
      <>
        <input aria-label="名称" defaultValue="hello world" />
        <EditContextMenu />
      </>,
    );
    const input = screen.getByLabelText('名称') as HTMLInputElement;
    input.focus();
    input.setSelectionRange(0, 5);
    openContextMenu(input);

    expect(item('剪切')).not.toHaveAttribute('aria-disabled');
    expect(item('复制')).not.toHaveAttribute('aria-disabled');

    await user.click(item('复制'));
    await waitFor(() => expect(clipboard.copyToClipboard).toHaveBeenCalledWith('hello'));
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('剪切、粘贴与全选更新受控输入值', async () => {
    const user = userEvent.setup();
    render(<ControlledHarness />);
    const input = screen.getByLabelText('名称') as HTMLInputElement;

    input.focus();
    input.setSelectionRange(6, 11);
    openContextMenu(input);
    await user.click(item('剪切'));
    await waitFor(() => expect(input.value).toBe('hello '));
    expect(clipboard.copyToClipboard).toHaveBeenCalledWith('world');

    clipboard.readClipboardText.mockResolvedValue('there');
    input.focus();
    input.setSelectionRange(6, 6);
    openContextMenu(input);
    await user.click(item('粘贴'));
    await waitFor(() => expect(input.value).toBe('hello there'));
    expect(clipboard.readClipboardText).toHaveBeenCalledTimes(1);

    input.focus();
    input.setSelectionRange(2, 2);
    openContextMenu(input);
    await user.click(item('全选'));
    await waitFor(() => expect(input.selectionStart).toBe(0));
    expect(input.selectionEnd).toBe('hello there'.length);
  });

  it('只读输入框禁用剪切与粘贴，禁用输入框不弹菜单', () => {
    render(
      <>
        <input aria-label="只读" defaultValue="readonly" readOnly />
        <input aria-label="禁用" defaultValue="x" disabled />
        <EditContextMenu />
      </>,
    );
    const readOnly = screen.getByLabelText('只读') as HTMLInputElement;
    readOnly.focus();
    readOnly.setSelectionRange(0, 4);
    openContextMenu(readOnly);
    expect(item('剪切')).toHaveAttribute('aria-disabled', 'true');
    expect(item('复制')).not.toHaveAttribute('aria-disabled');
    expect(item('粘贴')).toHaveAttribute('aria-disabled', 'true');
    expect(item('全选')).not.toHaveAttribute('aria-disabled');

    fireEvent.mouseDown(document.body);
    readOnly.setSelectionRange(1, 1);
    openContextMenu(readOnly);
    expect(item('剪切')).toHaveAttribute('aria-disabled', 'true');
    expect(item('复制')).toHaveAttribute('aria-disabled', 'true');

    fireEvent.mouseDown(document.body);
    openContextMenu(screen.getByLabelText('禁用'));
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('支持方向键导航、Enter 执行与 Esc / 外部点击 / 滚动 / 失焦关闭', async () => {
    render(
      <>
        <input aria-label="名称" defaultValue="hello world" />
        <EditContextMenu />
      </>,
    );
    const input = screen.getByLabelText('名称') as HTMLInputElement;
    input.focus();
    input.setSelectionRange(0, 5);
    openContextMenu(input);

    fireEvent.keyDown(window, { key: 'ArrowDown' });
    expect(item('剪切')).toHaveAttribute('data-active', 'true');
    fireEvent.keyDown(window, { key: 'ArrowDown' });
    expect(item('复制')).toHaveAttribute('data-active', 'true');
    fireEvent.keyDown(window, { key: 'Enter' });
    await waitFor(() => expect(clipboard.copyToClipboard).toHaveBeenCalledWith('hello'));
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    openContextMenu(input);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(input).toHaveFocus();

    openContextMenu(input);
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    openContextMenu(input);
    fireEvent.scroll(window);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();

    openContextMenu(input);
    act(() => {
      window.dispatchEvent(new Event('blur'));
    });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('在 Radix Dialog 内点击菜单不会把弹窗当成外部点击关闭，Esc 只关闭菜单', async () => {
    const onOpenChange = vi.fn();
    const user = userEvent.setup();
    render(
      <>
        <Dialog open onOpenChange={onOpenChange}>
          <DialogContent aria-describedby={undefined}>
            <DialogHeader title="编辑厂商" />
            <input aria-label="名称" defaultValue="hello world" />
          </DialogContent>
        </Dialog>
        <EditContextMenu />
      </>,
    );
    const input = screen.getByLabelText('名称') as HTMLInputElement;
    input.focus();
    input.setSelectionRange(0, 5);
    openContextMenu(input);

    await user.click(item('全选'));
    await waitFor(() => expect(screen.queryByRole('menu')).not.toBeInTheDocument());
    expect(onOpenChange).not.toHaveBeenCalledWith(false);
    expect(screen.getByRole('dialog', { name: '编辑厂商' })).toBeInTheDocument();

    openContextMenu(input);
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(onOpenChange).not.toHaveBeenCalledWith(false);
    expect(screen.getByRole('dialog', { name: '编辑厂商' })).toBeInTheDocument();
  });

  it('菜单定位被限制在视口内', () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 320 });
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 240 });
    render(
      <>
        <input aria-label="名称" />
        <EditContextMenu />
      </>,
    );
    openContextMenu(screen.getByLabelText('名称'), 300, 300);
    expect(menu()).toHaveStyle({ left: '136px', top: '84px' });
  });
});
