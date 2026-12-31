import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { VendorsPage } from '@/pages/VendorsPage';
import {
  defaultHandlers,
  healthIssueFixture,
  vendorB,
  vendorFixture,
} from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';
import type { Vendor } from '@/lib/types';

describe('VendorsPage（10.2）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('展示厂商列表、密钥掩码与健康标记，不显示接口地址', async () => {
    shell.set('health_issues', () => [healthIssueFixture]);
    renderWithProviders(<VendorsPage />);

    const cardA = await screen.findByTestId('vendor-card-v_a');
    expect(within(cardA).getByText('厂商甲')).toBeInTheDocument();
    expect(within(cardA).getByText('••••1234')).toBeInTheDocument();
    expect(cardA.textContent).not.toContain('sk-vendor-aaaa-1234');
    expect(within(cardA).getByText('冷却中').closest('span[title]')).toHaveAttribute(
      'title',
      expect.stringContaining('余额不足'),
    );
    expect(cardA.textContent).not.toContain('api.a.example');
    expect(cardA.textContent).not.toContain('Chat Completions');

    const cardB = screen.getByTestId('vendor-card-v_b');
    expect(within(cardB).getByText('健康')).toBeInTheDocument();

    // 冷却中的厂商有“恢复健康”按钮，健康的厂商没有。
    expect(within(cardA).getByRole('button', { name: '恢复健康' })).toBeInTheDocument();
    expect(within(cardB).queryByRole('button', { name: '恢复健康' })).not.toBeInTheDocument();
  });

  it('通过预置搜索并创建厂商：需要密钥、提示明文保存', async () => {
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    await screen.findByTestId('vendor-card-v_a');

    await user.click(screen.getByRole('button', { name: '添加厂商' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '添加厂商' })).toBeInTheDocument();

    const search = within(dialog).getByLabelText('搜索厂商名称或标识');
    await user.type(search, 'deep');
    expect(within(dialog).queryByTestId('preset-zhipu')).not.toBeInTheDocument();
    const option = within(dialog).getByTestId('preset-deepseek');
    await user.click(option);

    expect(within(dialog).getByText('https://api.deepseek.com/anthropic')).toBeInTheDocument();
    expect(within(dialog).getByText(/密钥将以明文形式保存在本机的应用数据目录中/)).toBeInTheDocument();

    // 密钥为空时不能保存。
    await user.click(within(dialog).getByRole('button', { name: '保存并接入' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('请填写厂商密钥');
    expect(shell.callsOf('create_vendor_from_preset')).toHaveLength(0);

    await user.type(within(dialog).getByLabelText(/厂商密钥/), 'sk-ds-test');
    await user.type(within(dialog).getByLabelText('显示名（可选）'), '我的 DeepSeek');
    await user.click(within(dialog).getByRole('button', { name: '保存并接入' }));

    await waitFor(() => expect(shell.callsOf('create_vendor_from_preset')).toHaveLength(1));
    expect(shell.callsOf('create_vendor_from_preset')[0]).toEqual({
      presetId: 'deepseek',
      apiKey: 'sk-ds-test',
      name: '我的 DeepSeek',
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    // 保存后会刷新厂商列表。
    expect(shell.callsOf('list_vendors').length).toBeGreaterThanOrEqual(2);
  });

  it('自定义厂商：至少填写一种协议地址，保存时提交端点、代理与超时', async () => {
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    await screen.findByTestId('vendor-card-v_a');

    await user.click(screen.getByRole('button', { name: '添加厂商' }));
    const addDialog = await screen.findByRole('dialog');
    await user.click(within(addDialog).getByRole('button', { name: '自定义厂商' }));

    const form = await screen.findByRole('dialog');
    expect(within(form).getByRole('heading', { name: '自定义厂商' })).toBeInTheDocument();
    expect(within(form).getByTestId('plaintext-notice')).toHaveTextContent('密钥将以明文形式保存在本机的应用数据目录中');

    await user.type(within(form).getByLabelText(/^名称/), '自建网关');
    await user.type(within(form).getByLabelText(/厂商密钥/), 'sk-custom');

    // 一种协议都没填时保存失败。
    await user.click(within(form).getByRole('button', { name: '保存' }));
    expect(await within(form).findByRole('alert')).toHaveTextContent('至少填写一种协议地址');
    expect(shell.callsOf('save_vendor')).toHaveLength(0);

    await user.type(
      within(form).getByLabelText('Chat Completions 地址'),
      'https://gw.example.com',
    );
    await user.selectOptions(within(form).getByLabelText('代理'), 'custom');
    await user.type(
      within(form).getByLabelText('代理地址'),
      'socks5h://127.0.0.1:1080',
    );
    const firstByte = within(form).getByLabelText('首字节超时（秒）');
    await user.clear(firstByte);
    await user.type(firstByte, '200');
    await user.type(within(form).getByLabelText('总超时（秒）'), '30');

    await user.click(within(form).getByRole('button', { name: '保存' }));

    await waitFor(() => expect(shell.callsOf('save_vendor')).toHaveLength(1));
    const saved = shell.callsOf('save_vendor')[0]?.vendor as Vendor;
    expect(saved.name).toBe('自建网关');
    expect(saved.api_key).toBe('sk-custom');
    expect(saved.endpoints).toEqual([
      { protocol: 'chat_completions', base_url: 'https://gw.example.com' },
    ]);
    expect(saved.proxy).toEqual({ mode: 'custom', url: 'socks5h://127.0.0.1:1080' });
    expect(saved.timeouts).toEqual({ first_byte_ms: 200_000, idle_ms: 300_000, total_ms: 30_000 });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('编辑厂商：密钥默认掩码，可手动查看；清空某协议地址后不再提交', async () => {
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    const cardA = await screen.findByTestId('vendor-card-v_a');

    await user.click(within(cardA).getByRole('button', { name: '编辑' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '编辑厂商' })).toBeInTheDocument();
    expect(within(dialog).getByText('当前密钥：••••1234')).toBeInTheDocument();

    const keyInput = within(dialog).getByLabelText('厂商密钥');
    expect(keyInput).toHaveAttribute('type', 'password');
    await user.click(within(dialog).getByRole('button', { name: '显示密钥' }));
    expect(keyInput).toHaveAttribute('type', 'text');

    const messagesInput = within(dialog).getByLabelText('Messages 地址');
    expect(messagesInput).toHaveValue('https://api.a.example/anthropic');
    await user.clear(messagesInput);

    // 名称清空时提示必填。
    const nameInput = within(dialog).getByLabelText(/^名称/);
    await user.clear(nameInput);
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('请填写厂商名称');
    expect(shell.callsOf('save_vendor')).toHaveLength(0);

    await user.type(nameInput, '厂商甲改');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() => expect(shell.callsOf('save_vendor')).toHaveLength(1));
    const saved = shell.callsOf('save_vendor')[0]?.vendor as Vendor;
    expect(saved.id).toBe('v_a');
    expect(saved.name).toBe('厂商甲改');
    expect(saved.endpoints).toEqual([
      { protocol: 'chat_completions', base_url: 'https://api.a.example/v1' },
    ]);
  });

  it('编辑厂商时可在底部勾选启用的模型并随保存提交', async () => {
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    const cardA = await screen.findByTestId('vendor-card-v_a');

    await user.click(within(cardA).getByRole('button', { name: '编辑' }));
    const dialog = await screen.findByRole('dialog');
    const list = await within(dialog).findByTestId('vendor-models-list');
    expect(within(dialog).getByText('已选 1 / 2')).toBeInTheDocument();
    const grid = within(dialog).getByTestId('vendor-models-grid');
    expect(grid.className).toContain('grid-cols-1');
    expect(grid.className).toContain('sm:grid-cols-2');
    const shared = within(list).getByTestId('vendor-model-shared') as HTMLInputElement;
    const embedding = within(list).getByTestId(
      'vendor-model-text-embedding-3-small',
    ) as HTMLInputElement;
    expect(shared).toBeChecked();
    expect(embedding).not.toBeChecked();

    // 弹窗内可直接刷新模型列表，刷新后保留当前勾选。
    await user.click(within(dialog).getByRole('button', { name: '刷新模型' }));
    await waitFor(() =>
      expect(shell.callsOf('refresh_vendor_models')).toEqual([{ vendorId: 'v_a' }]),
    );
    expect(await within(dialog).findByRole('status')).toHaveTextContent('已更新 3 个模型');
    expect(within(dialog).getByText('已选 1 / 2')).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '清空' }));
    expect(within(dialog).getByText('已选 0 / 2')).toBeInTheDocument();
    await user.click(embedding);
    expect(within(dialog).getByText('已选 1 / 2')).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() =>
      expect(shell.callsOf('set_vendor_enabled_models')).toEqual([
        { vendorId: 'v_a', modelIds: ['text-embedding-3-small'] },
      ]),
    );
    expect(shell.callsOf('save_vendor')).toHaveLength(1);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('厂商编辑的高级选项显示并清除上游请求 ID 规则', async () => {
    shell.set('list_vendors', () => [
      vendorFixture({
        id: 'v_a',
        name: '厂商甲',
        quirks: {
          ...vendorFixture().quirks,
          request_id_rules: { messages: ['header:x-request-id'], chat_completions: ['body:$.id'] },
        },
      }),
      vendorB(),
    ]);
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    const cardA = await screen.findByTestId('vendor-card-v_a');
    await user.click(within(cardA).getByRole('button', { name: '编辑' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByText('高级选项（方言开关）'));

    const rules = await within(dialog).findByTestId('vendor-request-id-rules');
    expect(rules).toHaveTextContent('Messages');
    expect(rules).toHaveTextContent('header:x-request-id');
    expect(rules).toHaveTextContent('body:$.id');

    await user.click(within(rules).getByRole('button', { name: '恢复自动识别' }));
    expect(rules).toHaveTextContent('自动识别');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() => expect(shell.callsOf('save_vendor')).toHaveLength(1));
    const saved = shell.callsOf('save_vendor')[0]?.vendor as Vendor;
    expect(saved.quirks.request_id_rules).toEqual({});
  });

  it('服务端校验失败时在表单内显示错误', async () => {
    shell.set('save_vendor', () => {
      throw { code: 'invalid', message: '代理地址需要以 http://、https://、socks5:// 或 socks5h:// 开头' };
    });
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    const cardA = await screen.findByTestId('vendor-card-v_a');

    await user.click(within(cardA).getByRole('button', { name: '编辑' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('代理地址需要以');
  });

  it('连通性测试、刷新模型、恢复健康与启用开关', async () => {
    shell.set('health_issues', () => [healthIssueFixture]);
    shell.set('test_vendor_connection', () => ({
      outcome: 'proxy_failed',
      detail: '连接被拒绝',
    }));
    shell.set('refresh_vendor_models', () => ({ Updated: { fetched: 12, skipped: 2 } }));
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    const cardA = await screen.findByTestId('vendor-card-v_a');

    await user.click(within(cardA).getByRole('button', { name: '连通性测试' }));
    await waitFor(() =>
      expect(within(cardA).getByRole('status')).toHaveTextContent('代理连接失败：连接被拒绝'),
    );
    expect(shell.callsOf('test_vendor_connection')[0]?.vendor).toMatchObject({ id: 'v_a' });

    await user.click(within(cardA).getByRole('button', { name: '刷新模型' }));
    await waitFor(() =>
      expect(within(cardA).getByRole('status')).toHaveTextContent('已更新 12 个模型，跳过 2 个异常条目'),
    );
    expect(shell.callsOf('refresh_vendor_models')).toEqual([{ vendorId: 'v_a' }]);

    await user.click(within(cardA).getByRole('button', { name: '恢复健康' }));
    await waitFor(() => expect(shell.callsOf('recover_vendor_health')).toEqual([{ id: 'v_a' }]));

    const toggle = within(cardA).getByRole('switch', { name: '启用 厂商甲' });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    await waitFor(() => expect(shell.callsOf('set_vendor_enabled')).toEqual([{ id: 'v_a', enabled: false }]));
  });

  it('支持上移下移与拖动调整优先级', async () => {
    let vendors: Vendor[] = [vendorFixture(), vendorB()];
    shell.set('list_vendors', () => vendors);
    shell.set('reorder_vendors', (args) => {
      const ids = args?.ids as string[];
      vendors = ids.map((id) => vendors.find((vendor) => vendor.id === id)).filter((v): v is Vendor => Boolean(v));
      return null;
    });
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    const list = await screen.findByRole('list', { name: '厂商列表' });
    expect(within(list).getAllByRole('listitem')[0]).toHaveAttribute('data-testid', 'vendor-card-v_a');

    await user.click(screen.getByRole('button', { name: '下移 厂商甲' }));
    await waitFor(() => expect(shell.callsOf('reorder_vendors')).toEqual([{ ids: ['v_b', 'v_a'] }]));
    await waitFor(() =>
      expect(within(list).getAllByRole('listitem')[0]).toHaveAttribute('data-testid', 'vendor-card-v_b'),
    );

    // 把厂商甲拖到厂商乙的位置：拖动过程中厂商乙上移让位，松手后提交新顺序。
    const cardA = within(list).getByTestId('vendor-card-v_a');
    const cardB = within(list).getByTestId('vendor-card-v_b');
    const rect = (top: number, height: number) =>
      ({
        x: 0,
        y: top,
        top,
        left: 0,
        right: 500,
        bottom: top + height,
        width: 500,
        height,
        toJSON: () => ({}),
      }) as DOMRect;
    // 当前列表顺序是 [厂商乙, 厂商甲]，把厂商甲向上拖回第一位。
    cardB.getBoundingClientRect = () => rect(0, 100);
    cardA.getBoundingClientRect = () => rect(100, 100);

    // jsdom 没有 PointerEvent，用 MouseEvent 补上 pointerId 触发同一套原生事件。
    const pointer = (type: string, clientY: number) => {
      const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientY });
      Object.defineProperty(event, 'pointerId', { value: 1 });
      return event;
    };
    fireEvent(cardA, pointer('pointerdown', 150));
    fireEvent(cardA, pointer('pointermove', 30));
    expect(cardB.style.transform).toBe('translateY(100px)');

    fireEvent(cardA, pointer('pointerup', 30));
    await waitFor(() =>
      expect(shell.callsOf('reorder_vendors')).toEqual([
        { ids: ['v_b', 'v_a'] },
        { ids: ['v_a', 'v_b'] },
      ]),
    );
    await waitFor(() =>
      expect(within(list).getAllByRole('listitem')[0]).toHaveAttribute('data-testid', 'vendor-card-v_a'),
    );
  });

  it('删除厂商需要二次确认', async () => {
    const user = userEvent.setup();
    renderWithProviders(<VendorsPage />);
    const cardA = await screen.findByTestId('vendor-card-v_a');

    await user.click(within(cardA).getByRole('button', { name: '删除' }));
    let dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '删除厂商' })).toBeInTheDocument();
    expect(dialog).toHaveTextContent('厂商甲');
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(shell.callsOf('delete_vendor')).toHaveLength(0);

    await user.click(within(cardA).getByRole('button', { name: '删除' }));
    dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '删除' }));
    await waitFor(() => expect(shell.callsOf('delete_vendor')).toEqual([{ id: 'v_a' }]));
  });
});
