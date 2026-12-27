import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { Button } from './Button';
import { ConfirmDialog, Dialog, DialogContent, DialogHeader } from './Dialog';
import { Field } from './Field';
import { Input, Textarea } from './Input';
import { Switch } from './Switch';
import { SimpleSelect } from './Select';

describe('Button', () => {
  it('点击时触发回调，进行中则禁用', async () => {
    const onClick = vi.fn();
    const user = userEvent.setup();
    const { rerender } = render(<Button onClick={onClick}>保存</Button>);
    await user.click(screen.getByRole('button', { name: '保存' }));
    expect(onClick).toHaveBeenCalledTimes(1);

    rerender(
      <Button onClick={onClick} loading>
        保存
      </Button>,
    );
    expect(screen.getByRole('button', { name: '保存' })).toBeDisabled();
  });
});

describe('Field', () => {
  it('有错误时显示错误而不是说明', () => {
    const { rerender } = render(
      <Field htmlFor="port" label="端口" hint="0 到 65535">
        <Input id="port" />
      </Field>,
    );
    expect(screen.getByText('0 到 65535')).toBeInTheDocument();
    rerender(
      <Field htmlFor="port" label="端口" hint="0 到 65535" error="端口超出范围">
        <Input id="port" invalid />
      </Field>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('端口超出范围');
    expect(screen.queryByText('0 到 65535')).not.toBeInTheDocument();
  });
});

describe('ConfirmDialog', () => {
  it('确认按钮触发回调，取消不触发', async () => {
    const onConfirm = vi.fn();
    const user = userEvent.setup();
    render(
      <ConfirmDialog
        open
        onOpenChange={() => {}}
        title="删除厂商"
        description="此操作不可撤销。"
        confirmText="删除"
        destructive
        onConfirm={onConfirm}
      />,
    );
    expect(await screen.findByRole('dialog', { name: '删除厂商' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '删除' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('没有标题时 Radix 会警告，所以标题必填', () => {
    render(
      <Dialog open onOpenChange={() => {}}>
        <DialogContent aria-describedby={undefined}>
          <DialogHeader title="提示" />
        </DialogContent>
      </Dialog>,
    );
    expect(screen.getByRole('dialog', { name: '提示' })).toBeInTheDocument();
  });
});

describe('Input 与 Textarea', () => {
  it('默认关闭拼写检查与自动填充，密码字段使用 new-password', () => {
    render(
      <>
        <Input aria-label="名称" />
        <Input aria-label="密钥" type="password" autoComplete="new-password" />
        <Textarea aria-label="提示" />
      </>,
    );
    const name = screen.getByLabelText('名称');
    expect(name).toHaveAttribute('autocomplete', 'off');
    expect(name).toHaveAttribute('spellcheck', 'false');

    expect(screen.getByLabelText('密钥')).toHaveAttribute('autocomplete', 'new-password');

    const hint = screen.getByLabelText('提示');
    expect(hint).toHaveAttribute('autocomplete', 'off');
    expect(hint).toHaveAttribute('spellcheck', 'false');
  });
});

describe('Switch 与 Select', () => {
  it('Switch 可切换，Select 可选择', async () => {
    const onCheckedChange = vi.fn();
    const onValueChange = vi.fn();
    const user = userEvent.setup();
    render(
      <>
        <Switch aria-label="启用厂商" onCheckedChange={onCheckedChange} />
        <SimpleSelect
          ariaLabel="代理模式"
          value="direct"
          onValueChange={onValueChange}
          options={[
            { value: 'system', label: '跟随系统' },
            { value: 'direct', label: '直连' },
          ]}
        />
      </>,
    );
    await user.click(screen.getByRole('switch', { name: '启用厂商' }));
    expect(onCheckedChange).toHaveBeenCalledWith(true);

    await user.click(screen.getByRole('combobox', { name: '代理模式' }));
    await user.click(await screen.findByRole('option', { name: '跟随系统' }));
    expect(onValueChange).toHaveBeenCalledWith('system');
  });
});
