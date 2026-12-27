import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

import { RoutesPage } from '@/pages/RoutesPage';
import { defaultHandlers, routeOverviewFixture } from '@/test/fixtures';
import { renderWithProviders } from '@/test/render';
import { shell } from '@/test/shellMock';
import type { RouteOverview, RouteRule } from '@/lib/types';

function cloneOverview(): RouteOverview {
  return JSON.parse(JSON.stringify(routeOverviewFixture)) as RouteOverview;
}

function applyRule(base: RouteOverview, rule: RouteRule): RouteOverview {
  const next = JSON.parse(JSON.stringify(base)) as RouteOverview;
  const existing = next.rules.find((item) => item.name === rule.name);
  const isEmpty = rule.targets.length === 0 && rule.excluded_vendors.length === 0;
  if (existing) {
    if (isEmpty) next.rules = next.rules.filter((item) => item.name !== rule.name);
    else Object.assign(existing, rule);
  } else if (!isEmpty) {
    next.rules.push(rule);
  }
  const route = next.routes.find((item) => item.name === rule.name);
  if (route && !route.is_alias) {
    const original = routeOverviewFixture.routes.find((item) => item.name === rule.name);
    route.excluded_vendors = rule.excluded_vendors;
    route.targets = (original?.targets ?? []).filter(
      (target) => !rule.excluded_vendors.includes(target.vendor_id),
    );
  }
  return next;
}

describe('RoutesPage（10.4）', () => {
  beforeEach(() => {
    shell.install(defaultHandlers());
  });

  it('展示聚合路由总览，并可按优先级调整厂商顺序', async () => {
    let overview = cloneOverview();
    overview.routes.push({
      name: 'other',
      is_alias: false,
      excluded_vendors: [],
      targets: [
        { vendor_id: 'v_a', vendor_name: '厂商甲', upstream_model: 'other', protocol: 'messages', healthy: true },
      ],
    });
    shell.set('route_overview', () => overview);
    shell.set('reorder_vendors', (args) => {
      const ids = args?.ids as string[];
      const vendors = ids
        .map((id) => overview.vendors.find((vendor) => vendor.id === id))
        .filter((v): v is RouteOverview['vendors'][number] => Boolean(v));
      overview = {
        ...overview,
        vendors: vendors.map((vendor, index) => ({ ...vendor, priority: index })),
      };
      return null;
    });
    const user = userEvent.setup();
    renderWithProviders(<RoutesPage />);

    const card = await screen.findByTestId('route-card-shared');
    expect(within(card).getAllByText('shared').length).toBeGreaterThan(0);
    expect(within(card).getByText('自动聚合')).toBeInTheDocument();
    const chain = within(card).getByText('厂商甲').closest('li')?.parentElement;
    expect(chain?.textContent).toMatch(/厂商甲[\s\S]*→[\s\S]*厂商乙/);

    const orderList = screen.getByTestId('vendor-order-list');
    expect(within(orderList).getAllByRole('listitem')[0]).toHaveTextContent('厂商甲');

    await user.click(screen.getByRole('button', { name: '下移 厂商甲' }));
    await waitFor(() =>
      expect(shell.callsOf('reorder_vendors')).toEqual([{ ids: ['v_b', 'v_a'] }]),
    );
    await waitFor(() =>
      expect(within(orderList).getAllByRole('listitem')[0]).toHaveTextContent('厂商乙'),
    );
  });

  it('按模型排除厂商，不影响其他模型；恢复后删除空规则', async () => {
    let overview = cloneOverview();
    overview.routes.push({
      name: 'other',
      is_alias: false,
      excluded_vendors: [],
      targets: [
        { vendor_id: 'v_a', vendor_name: '厂商甲', upstream_model: 'other', protocol: 'messages', healthy: true },
      ],
    });
    shell.set('route_overview', () => overview);
    shell.set('save_route_rule', (args) => {
      overview = applyRule(overview, args?.rule as RouteRule);
      return null;
    });
    shell.set('delete_route_rule', (args) => {
      overview = applyRule(overview, { name: String(args?.name), targets: [], excluded_vendors: [] });
      return null;
    });
    const user = userEvent.setup();
    renderWithProviders(<RoutesPage />);

    const card = await screen.findByTestId('route-card-shared');
    await user.click(within(card).getByRole('button', { name: '排除厂商 厂商甲' }));

    await waitFor(() =>
      expect(shell.callsOf('save_route_rule')).toEqual([
        { rule: { name: 'shared', targets: [], excluded_vendors: ['v_a'] } },
      ]),
    );
    await waitFor(() =>
      expect(within(card).getByRole('button', { name: '恢复厂商 厂商甲' })).toBeInTheDocument(),
    );
    expect(within(card).queryByText('Messages')).not.toBeInTheDocument();
    expect(within(card).getByText('Responses')).toBeInTheDocument();
    // 其他模型不受影响。
    const other = screen.getByTestId('route-card-other');
    expect(within(other).getByText('厂商甲')).toBeInTheDocument();
    expect(within(other).getByText('Messages')).toBeInTheDocument();

    // 恢复后规则为空，调用删除规则。
    await user.click(within(card).getByRole('button', { name: '恢复厂商 厂商甲' }));
    await waitFor(() =>
      expect(shell.callsOf('delete_route_rule')).toEqual([{ name: 'shared' }]),
    );
    await waitFor(() =>
      expect(within(card).getByRole('button', { name: '排除厂商 厂商甲' })).toBeInTheDocument(),
    );
    expect(within(card).getByText('厂商甲')).toBeInTheDocument();
  });

  it('新建别名：校验名称与目标，提交有序目标列表', async () => {
    const user = userEvent.setup();
    renderWithProviders(<RoutesPage />);
    await screen.findByTestId('route-card-shared');

    await user.click(screen.getByRole('button', { name: '新建别名' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '新建别名' })).toBeInTheDocument();

    // 名称为空。
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('请填写别名');

    await user.type(within(dialog).getByLabelText(/^别名/), 'fast');
    // 目标模型为空。
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('请为每个目标选择厂商并填写上游模型名');
    expect(shell.callsOf('save_route_rule')).toHaveLength(0);

    await user.type(within(dialog).getByLabelText('上游模型名 1'), 'shared');
    await user.click(within(dialog).getByRole('button', { name: '添加目标' }));
    await user.selectOptions(within(dialog).getByLabelText('厂商 2'), 'v_b');
    await user.type(within(dialog).getByLabelText('上游模型名 2'), 'deep-model');

    // 上移第二个目标，验证顺序被提交。
    await user.click(within(dialog).getByRole('button', { name: '上移第 2 个目标' }));
    expect(within(dialog).getByLabelText('厂商 1')).toHaveValue('v_b');
    expect(within(dialog).getByLabelText('上游模型名 1')).toHaveValue('deep-model');

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() =>
      expect(shell.callsOf('save_route_rule')).toEqual([
        {
          rule: {
            name: 'fast',
            targets: [
              { vendor_id: 'v_b', model: 'deep-model' },
              { vendor_id: 'v_a', model: 'shared' },
            ],
            excluded_vendors: [],
          },
        },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('编辑别名保留排除项；删除别名需确认', async () => {
    let overview = cloneOverview();
    const coding = overview.rules.find((rule) => rule.name === 'coding');
    if (coding) coding.excluded_vendors = ['v_a'];
    shell.set('route_overview', () => overview);
    shell.set('save_route_rule', (args) => {
      overview = applyRule(overview, args?.rule as RouteRule);
      return null;
    });
    shell.set('delete_route_rule', (args) => {
      overview = applyRule(overview, { name: String(args?.name), targets: [], excluded_vendors: [] });
      return null;
    });
    const user = userEvent.setup();
    renderWithProviders(<RoutesPage />);

    const card = await screen.findByTestId('alias-card-coding');
    await user.click(within(card).getByRole('button', { name: '编辑 coding' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('heading', { name: '编辑 · coding' })).toBeInTheDocument();
    expect(within(dialog).getByLabelText('上游模型名 1')).toHaveValue('shared');

    const modelInput = within(dialog).getByLabelText('上游模型名 1');
    await user.clear(modelInput);
    await user.type(modelInput, 'shared-v2');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() =>
      expect(shell.callsOf('save_route_rule')).toEqual([
        {
          rule: {
            name: 'coding',
            targets: [{ vendor_id: 'v_b', model: 'shared-v2' }],
            excluded_vendors: ['v_a'],
          },
        },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await user.click(within(screen.getByTestId('alias-card-coding')).getByRole('button', { name: '删除 coding' }));
    const confirm = await screen.findByRole('dialog');
    expect(within(confirm).getByRole('heading', { name: '删除别名' })).toBeInTheDocument();
    expect(confirm).toHaveTextContent('coding');
    await user.click(within(confirm).getByRole('button', { name: '删除' }));
    await waitFor(() => expect(shell.callsOf('delete_route_rule')).toEqual([{ name: 'coding' }]));
  });
});
