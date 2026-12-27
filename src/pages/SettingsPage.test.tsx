import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { SettingsPage } from '@/pages/SettingsPage';
import {
  defaultHandlers,
  settingsFixture,
  statusRunning,
  statusStopped,
} from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';
import type { Settings } from '@/lib/types';
import { setThemePreference } from '@/lib/theme';

describe('SettingsPage（10.7）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('展示服务状态、掩码密钥与数据目录，并可查看密钥', async () => {
    const user = userEvent.setup();
    renderWithProviders(<SettingsPage />);

    const keyBox = await screen.findByTestId('settings-access-key');
    expect(keyBox).toHaveTextContent('••••cdef');
    expect(keyBox).not.toHaveTextContent(settingsFixture.access_key);

    await user.click(screen.getByRole('button', { name: '显示密钥' }));
    expect(keyBox).toHaveTextContent(settingsFixture.access_key);
    await user.click(screen.getByRole('button', { name: '隐藏密钥' }));
    expect(keyBox).toHaveTextContent('••••cdef');

    expect(screen.getByText('运行中')).toBeInTheDocument();
    expect(screen.getByText('http://127.0.0.1:7788')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByTestId('data-dir-path')).toHaveTextContent(
        'C:\\Users\\tester\\AppData\\Roaming\\com.agentsrouter.desktop',
      ),
    );
  });

  it('保存监听地址、端口、尝试次数上限与会话粘性；端口非法时提示', async () => {
    const user = userEvent.setup();
    renderWithProviders(<SettingsPage />);
    const portInput = await screen.findByLabelText('端口');

    // 端口超出范围。
    await user.clear(portInput);
    await user.type(portInput, '70000');
    await user.click(screen.getByRole('button', { name: '保存设置' }));
    expect(await screen.findByTestId('settings-error')).toHaveTextContent('端口必须在 1 到 65535 之间');
    expect(shell.callsOf('update_settings')).toHaveLength(0);

    // 尝试次数为 0。
    await user.clear(portInput);
    await user.type(portInput, '7790');
    const attemptsInput = screen.getByLabelText('尝试次数上限');
    await user.clear(attemptsInput);
    await user.type(attemptsInput, '0');
    await user.click(screen.getByRole('button', { name: '保存设置' }));
    expect(await screen.findByTestId('settings-error')).toHaveTextContent('尝试次数上限至少为 1');
    expect(shell.callsOf('update_settings')).toHaveLength(0);

    await user.clear(attemptsInput);
    await user.type(attemptsInput, '6');
    await user.selectOptions(screen.getByLabelText('监听地址'), 'localhost');
    await user.click(screen.getByRole('switch', { name: '会话粘性' }));

    const statusBefore = shell.callsOf('service_status').length;
    await user.click(screen.getByRole('button', { name: '保存设置' }));

    await waitFor(() => expect(shell.callsOf('update_settings')).toHaveLength(1));
    const payload = shell.callsOf('update_settings')[0]?.settings as Settings;
    expect(payload).toMatchObject({
      listen_host: 'localhost',
      listen_port: 7790,
      max_attempts: 6,
      session_affinity: false,
      require_access_key: true,
      access_key: settingsFixture.access_key,
    });
    expect(await screen.findByText('已保存并生效')).toBeInTheDocument();
    await waitFor(() => {
      expect(shell.callsOf('service_status').length).toBeGreaterThan(statusBefore);
    });
  });

  it('关闭密钥校验时显示风险提示并提交保存', async () => {
    const user = userEvent.setup();
    renderWithProviders(<SettingsPage />);
    const switchControl = await screen.findByRole('switch', { name: '要求访问密钥' });
    expect(switchControl).toBeChecked();
    expect(screen.queryByTestId('key-check-risk')).not.toBeInTheDocument();

    await user.click(switchControl);
    expect(switchControl).not.toBeChecked();
    const risk = await screen.findByTestId('key-check-risk');
    expect(risk).toHaveTextContent('风险提示：关闭后，本机上的任何程序都可以在不提供密钥的情况下调用此出口并消耗你的厂商额度。');

    await user.click(screen.getByRole('button', { name: '保存设置' }));
    await waitFor(() => expect(shell.callsOf('update_settings')).toHaveLength(1));
    expect((shell.callsOf('update_settings')[0]?.settings as Settings).require_access_key).toBe(false);
    // 保存后仍然显示风险提示。
    expect(await screen.findByText('已保存并生效')).toBeInTheDocument();
    expect(screen.getByTestId('key-check-risk')).toBeInTheDocument();

    await user.click(screen.getByRole('switch', { name: '要求访问密钥' }));
    expect(screen.queryByTestId('key-check-risk')).not.toBeInTheDocument();
  });

  it('重新生成访问密钥需要确认，确认后更新密钥显示', async () => {
    const user = userEvent.setup();
    renderWithProviders(<SettingsPage />);
    await screen.findByTestId('settings-access-key');

    await user.click(screen.getByRole('button', { name: '重新生成' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '重新生成访问密钥' })).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(shell.callsOf('regenerate_access_key')).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: '重新生成' }));
    const confirm = await screen.findByRole('dialog');
    await user.click(within(confirm).getByRole('button', { name: '重新生成' }));

    await waitFor(() => expect(shell.callsOf('regenerate_access_key')).toHaveLength(1));
    await waitFor(() =>
      expect(screen.getByTestId('settings-access-key')).toHaveTextContent('••••ffff'),
    );
    expect(await screen.findByText('访问密钥已重新生成，旧密钥已失效')).toBeInTheDocument();
  });

  it('开机自启开关、打开数据目录与更新模型资料', async () => {
    const user = userEvent.setup();
    renderWithProviders(<SettingsPage />);

    const autostart = await screen.findByRole('switch', { name: '开机自动启动' });
    await waitFor(() => expect(autostart).toBeEnabled());
    expect(autostart).not.toBeChecked();
    expect(screen.getByText('已关闭')).toBeInTheDocument();
    await user.click(autostart);
    await waitFor(() => expect(shell.callsOf('set_autostart')).toEqual([{ enabled: true }]));
    await waitFor(() => expect(autostart).toBeChecked());
    expect(screen.getByText('已开启')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '打开数据目录' }));
    await waitFor(() => expect(shell.callsOf('open_data_dir')).toHaveLength(1));

    await user.click(screen.getByRole('button', { name: '更新模型资料' }));
    expect(
      await screen.findByText('已更新：701 个模型（资料日期 2026-12-20）'),
    ).toBeInTheDocument();
    expect(shell.callsOf('update_model_catalog')).toHaveLength(1);

    shell.set('update_model_catalog', () => {
      throw { code: 'catalog_update', message: '下载模型资料失败: 网络不可达' };
    });
    await user.click(screen.getByRole('button', { name: '更新模型资料' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('下载模型资料失败: 网络不可达');
  });

  it('启动、停止与重启服务并同步状态', async () => {
    let current = statusRunning;
    shell.set('service_status', () => current);
    shell.set('stop_server', () => {
      current = statusStopped;
      return current;
    });
    shell.set('start_server', () => {
      current = statusRunning;
      return current;
    });
    shell.set('restart_server', () => {
      current = { ...statusRunning, port: 7789, base_url: 'http://127.0.0.1:7789' };
      return current;
    });
    const user = userEvent.setup();
    renderWithProviders(<SettingsPage />);
    await screen.findByText('运行中');

    await user.click(screen.getByRole('button', { name: '停止服务' }));
    await waitFor(() => expect(shell.callsOf('stop_server')).toHaveLength(1));
    await waitFor(() => expect(screen.getByText('未启动')).toBeInTheDocument());
    expect(screen.getByRole('button', { name: '启动服务' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '停止服务' })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '启动服务' }));
    await waitFor(() => expect(shell.callsOf('start_server')).toHaveLength(1));
    await waitFor(() => expect(screen.getByText('运行中')).toBeInTheDocument());

    await user.click(screen.getByRole('button', { name: '重启服务' }));
    await waitFor(() => expect(shell.callsOf('restart_server')).toHaveLength(1));
    await waitFor(() => expect(screen.getByText('http://127.0.0.1:7789')).toBeInTheDocument());
  });

  it('外观主题：可切换跟随系统 / 浅色 / 深色，并记住选择', async () => {
    const user = userEvent.setup();
    setThemePreference('system');
    renderWithProviders(<SettingsPage />);

    const group = await screen.findByRole('group', { name: '主题' });
    expect(within(group).getByRole('button', { name: '跟随系统' })).toHaveAttribute('aria-pressed', 'true');

    await user.click(within(group).getByRole('button', { name: '深色' }));
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(window.localStorage.getItem('agentsrouter.theme')).toBe('dark');
    expect(within(group).getByRole('button', { name: '深色' })).toHaveAttribute('aria-pressed', 'true');

    await user.click(within(group).getByRole('button', { name: '浅色' }));
    expect(document.documentElement.dataset.theme).toBe('light');
    expect(window.localStorage.getItem('agentsrouter.theme')).toBe('light');

    await user.click(within(group).getByRole('button', { name: '跟随系统' }));
    expect(window.localStorage.getItem('agentsrouter.theme')).toBe('system');
    setThemePreference('system');
  });
});
