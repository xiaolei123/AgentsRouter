import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { ConnectPage } from '@/pages/ConnectPage';
import {
  connectInfoFixture,
  defaultHandlers,
  outletFailFixture,
  outletOkFixture,
} from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';

describe('ConnectPage（10.6）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('展示带 /v1 与不带 /v1 两种地址、掩码密钥并支持一键复制', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ConnectPage />);

    expect(await screen.findByTestId('addr-no-v1')).toHaveTextContent('http://127.0.0.1:7788');
    expect(screen.getByTestId('addr-no-v1')).toHaveClass('select-text');
    expect(screen.getByTestId('addr-v1')).toHaveTextContent('http://127.0.0.1:7788/v1');
    expect(screen.getByTestId('addr-v1')).toHaveClass('select-text');
    const keyValue = screen.getByTestId('access-key-value');
    expect(keyValue).toHaveTextContent('••••cdef');
    expect(keyValue).toHaveClass('select-text');
    expect(keyValue).not.toHaveTextContent(connectInfoFixture.access_key);

    await user.click(screen.getByRole('button', { name: '复制地址（不带 /v1）' }));
    await waitFor(() =>
      expect(shell.callsOf('copy_text')).toContainEqual({ text: 'http://127.0.0.1:7788' }),
    );

    await user.click(screen.getByRole('button', { name: '复制基地址（带 /v1）' }));
    await waitFor(() =>
      expect(shell.callsOf('copy_text')).toContainEqual({ text: 'http://127.0.0.1:7788/v1' }),
    );

    await user.click(screen.getByRole('button', { name: '显示密钥' }));
    expect(keyValue).toHaveTextContent(connectInfoFixture.access_key);
    await user.click(screen.getByRole('button', { name: '隐藏密钥' }));
    expect(keyValue).toHaveTextContent('••••cdef');

    await user.click(screen.getByRole('button', { name: '复制密钥' }));
    await waitFor(() =>
      expect(shell.callsOf('copy_text')).toContainEqual({ text: connectInfoFixture.access_key }),
    );
  });

  it('四份客户端指引包含协议、地址、密钥填法与当前模型名', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ConnectPage />);
    await screen.findByTestId('guide-codex');

    const codex = screen.getByTestId('guide-codex');
    expect(codex).toHaveClass('select-text');
    expect(within(codex).getByText('Responses')).toBeInTheDocument();
    expect(within(codex).getAllByText(/http:\/\/127\.0\.0\.1:7788\/v1/).length).toBeGreaterThan(0);
    expect(codex).toHaveTextContent(connectInfoFixture.access_key);
    expect(within(codex).getByText('coding、shared')).toBeInTheDocument();
    expect(codex).toHaveTextContent('AGENTS_ROUTER_API_KEY');

    await user.click(screen.getByRole('tab', { name: 'Claude Code' }));
    const claude = await screen.findByTestId('guide-claude-code');
    expect(within(claude).getByText('Messages')).toBeInTheDocument();
    expect(within(claude).getByText('http://127.0.0.1:7788')).toBeInTheDocument();
    expect(claude).toHaveTextContent('ANTHROPIC_BASE_URL');
    expect(claude).toHaveTextContent('ANTHROPIC_AUTH_TOKEN');
    expect(claude).toHaveTextContent(connectInfoFixture.access_key);
    expect(within(claude).getByText('coding、shared')).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: 'ZCode' }));
    const zcode = await screen.findByTestId('guide-zcode');
    expect(within(zcode).getByText('Anthropic Messages')).toBeInTheDocument();
    expect(zcode).toHaveTextContent('自定义供应商');
    expect(zcode).toHaveTextContent('http://127.0.0.1:7788');
    expect(zcode).toHaveTextContent(connectInfoFixture.access_key);

    await user.click(screen.getByRole('tab', { name: '通用 OpenAI 兼容客户端' }));
    const generic = await screen.findByTestId('guide-openai-compatible');
    expect(within(generic).getByText('Chat Completions')).toBeInTheDocument();
    expect(generic).toHaveTextContent('http://127.0.0.1:7788/v1');
    expect(generic).toHaveTextContent('API Base');
  });

  it('指引中的地址跟随当前端口设置变化', async () => {
    shell.set('connect_info', () => ({
      ...connectInfoFixture,
      base_url: 'http://127.0.0.1:8899',
    }));
    const user = userEvent.setup();
    renderWithProviders(<ConnectPage />);
    const codex = await screen.findByTestId('guide-codex');
    expect(codex).toHaveTextContent('http://127.0.0.1:8899/v1');
    await user.click(screen.getByRole('tab', { name: 'Claude Code' }));
    const claude = await screen.findByTestId('guide-claude-code');
    expect(within(claude).getByText('http://127.0.0.1:8899')).toBeInTheDocument();
    expect(screen.getByTestId('addr-v1')).toHaveTextContent('http://127.0.0.1:8899/v1');
  });

  it('关闭密钥校验后显示提示，并说明密钥栏可填任意非空内容', async () => {
    shell.set('connect_info', () => ({
      ...connectInfoFixture,
      require_access_key: false,
      models: ['m', 'coding'],
    }));
    const user = userEvent.setup();
    renderWithProviders(<ConnectPage />);

    expect(await screen.findByTestId('key-check-off')).toHaveTextContent('已关闭密钥校验');
    expect(screen.getByTestId('key-check-off')).toHaveTextContent('任意非空内容');

    const codex = screen.getByTestId('guide-codex');
    expect(codex).toHaveTextContent('可填任意非空内容');
    const modelList = screen.getByRole('list', { name: '可用模型名' });
    expect(within(modelList).getByText('m')).toBeInTheDocument();
    expect(within(modelList).getByText('m')).toHaveClass('select-text');
    expect(within(modelList).getByText('coding')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '复制模型名 m' }));
    await waitFor(() => expect(shell.callsOf('copy_text')).toContainEqual({ text: 'm' }));

    await user.click(screen.getByRole('tab', { name: 'Claude Code' }));
    const claude = await screen.findByTestId('guide-claude-code');
    expect(claude).toHaveTextContent('可填任意非空内容');
  });

  it('通过出口发送测试：成功显示厂商与耗时，失败显示原因与每次尝试的厂商', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ConnectPage />);
    await screen.findByTestId('guide-codex');

    await user.click(screen.getByRole('button', { name: '发送测试' }));
    const result = await screen.findByTestId('outlet-test-result');
    expect(result).toHaveClass('select-text');
    expect(within(result).getByText('成功')).toBeInTheDocument();
    expect(result).toHaveTextContent('厂商甲（v_a/shared）');
    expect(result).toHaveTextContent('耗时 456 ms');
    expect(result).toHaveTextContent('状态码 200');
    expect(result).toHaveTextContent('OK');
    expect(result).toHaveTextContent('厂商甲（成功）');
    expect(shell.callsOf('send_outlet_test')).toEqual([
      { model: 'coding', prompt: '你好，请回复 OK' },
    ]);
    expect(outletOkFixture.ok).toBe(true);

    shell.set('send_outlet_test', () => outletFailFixture);
    await user.selectOptions(screen.getByLabelText('模型'), 'shared');
    const prompt = screen.getByLabelText('测试消息');
    await user.clear(prompt);
    await user.type(prompt, 'ping');
    await user.click(screen.getByRole('button', { name: '发送测试' }));

    await waitFor(() =>
      expect(screen.getByTestId('outlet-test-result')).toHaveTextContent('失败'),
    );
    const failed = screen.getByTestId('outlet-test-result');
    expect(failed).toHaveTextContent('所有目标都失败：余额不足');
    expect(failed).toHaveTextContent('厂商甲（额度耗尽）');
    expect(failed).toHaveTextContent('厂商乙（瞬时故障，探测回放）');
    await waitFor(() =>
      expect(shell.callsOf('send_outlet_test')[1]).toEqual({ model: 'shared', prompt: 'ping' }),
    );
  });
});
