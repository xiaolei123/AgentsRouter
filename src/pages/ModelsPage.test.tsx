import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { ModelsPage } from '@/pages/ModelsPage';
import { defaultHandlers } from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';
import type { ModelOverride } from '@/lib/types';

describe('ModelsPage（10.3）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('按厂商与类型筛选，展示上下文窗口与能力', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ModelsPage />);

    await screen.findByTestId('model-row-v_a-shared');
    expect(screen.getByText('共 4 个模型')).toBeInTheDocument();

    const rowA = screen.getByTestId('model-row-v_a-shared');
    expect(within(rowA).getByText('128K')).toBeInTheDocument();
    expect(within(rowA).getByText('8.2K')).toBeInTheDocument();
    expect(within(rowA).getByText('工具调用：支持')).toBeInTheDocument();
    expect(within(rowA).getByText('图片输入：不支持')).toBeInTheDocument();
    expect(within(rowA).getByText('推理：未知')).toBeInTheDocument();

    const manualRow = screen.getByTestId('model-row-v_b-my-model');
    expect(within(manualRow).getByText('手动')).toBeInTheDocument();

    // 按厂商筛选。
    await user.selectOptions(screen.getByLabelText('厂商筛选'), 'v_a');
    expect(screen.getByText('共 2 个模型')).toBeInTheDocument();
    expect(screen.getByTestId('model-row-v_a-shared')).toBeInTheDocument();
    expect(screen.queryByTestId('model-row-v_b-shared')).not.toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('厂商筛选'), 'all');

    // 按类型筛选。
    await user.click(screen.getByRole('button', { name: '其他（非对话）' }));
    expect(screen.getByText('共 1 个模型')).toBeInTheDocument();
    expect(screen.getByTestId('model-row-v_a-text-embedding-3-small')).toBeInTheDocument();
    expect(within(screen.getByTestId('model-row-v_a-text-embedding-3-small')).getByText('已隐藏')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '对话' }));
    expect(screen.getByText('共 3 个模型')).toBeInTheDocument();
    expect(screen.queryByTestId('model-row-v_a-text-embedding-3-small')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '全部' }));
    expect(screen.getByText('共 4 个模型')).toBeInTheDocument();
  });

  it('隐藏与显示模型调用 set_model_override 并保留能力值', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ModelsPage />);
    const rowA = await screen.findByTestId('model-row-v_a-shared');

    await user.click(within(rowA).getByRole('button', { name: '隐藏 shared（厂商甲）' }));
    await waitFor(() => expect(shell.callsOf('set_model_override')).toHaveLength(1));
    expect(shell.callsOf('set_model_override')[0]).toEqual({
      vendorId: 'v_a',
      modelId: 'shared',
      value: {
        hidden: true,
        context_window: 128000,
        max_output_tokens: 8192,
        tool_call: true,
        vision: false,
        reasoning: null,
      },
    });

    const hiddenRow = screen.getByTestId('model-row-v_a-text-embedding-3-small');
    await user.click(
      within(hiddenRow).getByRole('button', { name: '显示 text-embedding-3-small（厂商甲）' }),
    );
    await waitFor(() => expect(shell.callsOf('set_model_override')).toHaveLength(2));
    const value = shell.callsOf('set_model_override')[1]?.value as ModelOverride;
    expect(value.hidden).toBe(false);
  });

  it('手动添加模型：校验必填，提交厂商与模型 id', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ModelsPage />);
    await screen.findByTestId('model-row-v_a-shared');

    await user.click(screen.getByRole('button', { name: '手动添加模型' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '手动添加模型' })).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('请填写模型 id');
    expect(shell.callsOf('add_manual_model')).toHaveLength(0);

    await user.selectOptions(within(dialog).getByLabelText(/^厂商/), 'v_b');
    await user.type(within(dialog).getByLabelText(/^模型 id/), ' my-new-model ');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));

    await waitFor(() => expect(shell.callsOf('add_manual_model')).toEqual([
      { vendorId: 'v_b', modelId: 'my-new-model' },
    ]));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(shell.callsOf('list_models').length).toBeGreaterThanOrEqual(2);
  });

  it('编辑模型能力：覆盖上下文窗口与能力标记', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ModelsPage />);
    const rowA = await screen.findByTestId('model-row-v_a-shared');

    await user.click(within(rowA).getByRole('button', { name: '编辑能力 shared（厂商甲）' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '编辑能力 · shared' })).toBeInTheDocument();
    expect(within(dialog).getByText('当前生效：128K')).toBeInTheDocument();
    expect(within(dialog).getByText('当前生效：支持')).toBeInTheDocument();

    // 非正整数被拒绝。
    const contextInput = within(dialog).getByLabelText('上下文窗口');
    await user.type(contextInput, '0');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('请填写正整数');
    expect(shell.callsOf('set_model_override')).toHaveLength(0);

    await user.clear(contextInput);
    await user.type(contextInput, '200000');
    await user.type(within(dialog).getByLabelText('最大输出'), '16000');
    await user.selectOptions(within(dialog).getByLabelText('工具调用'), 'no');
    await user.selectOptions(within(dialog).getByLabelText('图片输入'), 'yes');
    await user.selectOptions(within(dialog).getByLabelText('推理'), 'yes');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));

    await waitFor(() => expect(shell.callsOf('set_model_override')).toHaveLength(1));
    expect(shell.callsOf('set_model_override')[0]).toEqual({
      vendorId: 'v_a',
      modelId: 'shared',
      value: {
        hidden: false,
        context_window: 200000,
        max_output_tokens: 16000,
        tool_call: false,
        vision: true,
        reasoning: true,
      },
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('移除模型需要确认', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ModelsPage />);
    const row = await screen.findByTestId('model-row-v_b-my-model');

    await user.click(within(row).getByRole('button', { name: '删除 my-model（厂商乙）' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '移除模型' })).toBeInTheDocument();
    expect(dialog).toHaveTextContent('my-model');
    await user.click(within(dialog).getByRole('button', { name: '删除' }));
    await waitFor(() => expect(shell.callsOf('remove_model')).toEqual([
      { vendorId: 'v_b', modelId: 'my-model' },
    ]));
  });
});
