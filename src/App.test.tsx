import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { App } from '@/App';
import { EVENT_NAMES } from '@/lib/events';
import { defaultHandlers, statusRunning, statusStopped } from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';

describe('App 框架（10.1 / 10.8）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('渲染布局、六个页签与服务运行状态', async () => {
    renderWithProviders(<App />);

    const nav = screen.getByRole('navigation', { name: '主导航' });
    for (const label of ['厂商', '模型', '路由', '日志', '统计', '接入', '设置']) {
      expect(within(nav).getByRole('button', { name: label })).toBeInTheDocument();
    }
    expect(within(nav).getByRole('button', { name: '厂商' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('heading', { level: 1, name: '厂商' })).toBeInTheDocument();

    const status = avenueStatus();
    await waitFor(() => expect(status).toHaveTextContent('运行中'));
    expect(status).toHaveTextContent('http://127.0.0.1:7788');
    expect(document.documentElement.dataset.theme).toBe('light');
  });

  it('订阅外壳事件并跟随 server-status-changed 更新状态；可切换页签', async () => {
    shell.set('service_status', () => statusStopped);
    shell.set('recent_logs', () => []);
    const user = userEvent.setup();
    renderWithProviders(<App />);

    await waitFor(() => expect(avenueStatus()).toHaveTextContent('未启动'));
    await waitFor(() => expect(shell.subscribedEvents()).toContain(EVENT_NAMES.serverStatusChanged));

    act(() => {
      shell.emit(EVENT_NAMES.serverStatusChanged, statusRunning);
    });
    await waitFor(() => expect(avenueStatus()).toHaveTextContent('运行中'));
    expect(avenueStatus()).toHaveTextContent('http://127.0.0.1:7788');

    await user.click(screen.getByRole('button', { name: '日志' }));
    expect(await screen.findByRole('heading', { level: 1, name: '日志' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '日志' })).toHaveAttribute('aria-current', 'page');
  });

  it('启动失败时显示原因，并可修改端口后恢复运行', async () => {
    shell.set('service_status', () => ({
      running: false,
      host: '127.0.0.1',
      port: 7788,
      base_url: null,
      error: '端口 7788 已被占用',
    }));
    const user = userEvent.setup();
    renderWithProviders(<App />);

    const banner = await screen.findByTestId('server-error-banner');
    expect(banner).toHaveTextContent('出口服务启动失败');
    expect(banner).toHaveTextContent('端口 7788 已被占用');
    expect(within(banner).getByText('端口 7788 已被占用')).toHaveClass('select-text');
    await waitFor(() => expect(avenueStatus()).toHaveTextContent('未启动'));

    await user.click(screen.getByRole('button', { name: '修改端口' }));
    expect(await screen.findByRole('heading', { level: 1, name: '设置' })).toBeInTheDocument();
    expect(await screen.findByTestId('startup-error-reason')).toHaveTextContent('端口 7788 已被占用');
    expect(screen.getByTestId('startup-error-reason')).toHaveClass('select-text');

    const portInput = screen.getByLabelText('端口');
    expect(portInput).toHaveValue(7788);
    await waitFor(() => expect(portInput).toHaveFocus());
    shell.set('update_settings', (args) => {
      shell.set('service_status', () => ({
        ...statusRunning,
        port: 7789,
        base_url: 'http://127.0.0.1:7789',
      }));
      return args?.settings ?? null;
    });
    await user.clear(portInput);
    await user.type(portInput, '7789');
    await user.click(screen.getByRole('button', { name: '保存设置' }));

    await waitFor(() => {
      const calls = shell.callsOf('update_settings');
      expect(calls).toHaveLength(1);
      expect((calls[0]?.settings as { listen_port: number }).listen_port).toBe(7789);
    });
    await waitFor(() => expect(screen.queryByText('出口服务启动失败')).not.toBeInTheDocument());
    await waitFor(() => expect(avenueStatus()).toHaveTextContent('http://127.0.0.1:7789'));
    expect(screen.queryByTestId('startup-error-reason')).not.toBeInTheDocument();
  });

  it('服务层初始化失败时界面仍打开并显示原因', async () => {
    shell.set('service_status', () => {
      throw { code: 'data_dir', message: '无法读取应用数据目录' };
    });
    shell.set('service_init_error', () => ({ code: 'data_dir', message: '无法读取应用数据目录' }));
    renderWithProviders(<App initialPage="settings" />);

    const banner = await screen.findByTestId('server-error-banner');
    expect(banner).toHaveTextContent('无法读取应用数据目录');
    expect(screen.getByTestId('init-error-notice')).toHaveTextContent('无法读取应用数据目录');
    expect(screen.getByTestId('init-error-notice')).toHaveClass('select-text');
    await waitFor(() => expect(avenueStatus()).toHaveTextContent('未启动'));
  });
});

function avenueStatus(): HTMLElement {
  return screen.getByRole('status', { name: /出口服务状态/ });
}
