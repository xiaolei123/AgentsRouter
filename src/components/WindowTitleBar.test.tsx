import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
vi.mock('@/lib/window', () => ({
  minimizeWindow: vi.fn(async () => {}),
  toggleMaximizeWindow: vi.fn(async () => {}),
  closeWindow: vi.fn(async () => {}),
  isWindowMaximized: vi.fn(async () => false),
  onWindowResized: vi.fn(async () => () => {}),
  isMacOS: vi.fn(() => false),
}));

import { WindowControls, WindowToolbar } from '@/components/WindowTitleBar';
import {
  closeWindow,
  isMacOS,
  isWindowMaximized,
  minimizeWindow,
  onWindowResized,
  toggleMaximizeWindow,
} from '@/lib/window';
import { defaultHandlers } from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';

describe('WindowTitleBar 窗口控制与顶栏', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
    vi.clearAllMocks();
    vi.mocked(isWindowMaximized).mockResolvedValue(false);
    vi.mocked(onWindowResized).mockResolvedValue(() => {});
  });

  it('三个窗口控制点具有中文可访问名称并调用对应窗口动作', async () => {
    const user = userEvent.setup();
    render(<WindowControls />);

    const close = await screen.findByRole('button', { name: '关闭窗口' });
    const minimize = screen.getByRole('button', { name: '最小化窗口' });
    const zoom = screen.getByRole('button', { name: '放大窗口' });
    expect(close).toHaveAttribute('title', '关闭窗口');
    expect(minimize).toHaveAttribute('title', '最小化窗口');
    expect(zoom).toHaveAttribute('title', '放大窗口');

    await user.click(close);
    expect(closeWindow).toHaveBeenCalledTimes(1);

    await user.click(minimize);
    expect(minimizeWindow).toHaveBeenCalledTimes(1);
  });

  it('放大 / 还原控制的可访问名称随最大化状态切换', async () => {
    const user = userEvent.setup();
    render(<WindowControls />);

    const zoom = await screen.findByRole('button', { name: '放大窗口' });
    await waitFor(() => expect(isWindowMaximized).toHaveBeenCalled());

    vi.mocked(isWindowMaximized).mockResolvedValue(true);
    await user.click(zoom);
    expect(toggleMaximizeWindow).toHaveBeenCalledTimes(1);
    expect(await screen.findByRole('button', { name: '还原窗口' })).toHaveAttribute('title', '还原窗口');

    vi.mocked(isWindowMaximized).mockResolvedValue(false);
    await user.click(screen.getByRole('button', { name: '还原窗口' }));
    expect(await screen.findByRole('button', { name: '放大窗口' })).toBeInTheDocument();
    expect(toggleMaximizeWindow).toHaveBeenCalledTimes(2);
  });

  it('macOS 不渲染自绘控制点，交给系统原生红绿灯', () => {
    vi.mocked(isMacOS).mockReturnValue(true);
    render(<WindowControls />);

    expect(screen.queryByRole('button', { name: '关闭窗口' })).toBeNull();
    expect(screen.queryByRole('button', { name: '最小化窗口' })).toBeNull();
    expect(screen.queryByRole('button', { name: '放大窗口' })).toBeNull();
  });

  it('platform 覆盖优先于自动判定', () => {
    vi.mocked(isMacOS).mockReturnValue(true);
    const { rerender } = render(<WindowControls platform="default" />);
    expect(screen.getByRole('button', { name: '关闭窗口' })).toBeInTheDocument();

    rerender(<WindowControls platform="macos" />);
    expect(screen.queryByRole('button', { name: '关闭窗口' })).toBeNull();
  });

  it('顶栏渲染一级标题、拖动区与服务状态', async () => {
    renderWithProviders(<WindowToolbar title="日志" />);

    expect(screen.getByRole('heading', { level: 1, name: '日志' })).toBeInTheDocument();
    expect(document.querySelectorAll('[data-tauri-drag-region]').length).toBeGreaterThanOrEqual(2);
    const status = await screen.findByRole('status', { name: /出口服务状态/ });
    await waitFor(() => expect(status).toHaveTextContent('运行中'));
    expect(status).toHaveTextContent('http://127.0.0.1:7788');
  });
});
