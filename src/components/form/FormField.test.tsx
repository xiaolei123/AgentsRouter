import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { z } from 'zod';
import { Button } from '@/components/ui/Button';
import { Input } from '@/components/ui/Input';
import { FormField, useZodForm } from './FormField';

const schema = z.object({
  name: z.string().min(1, '请填写名称'),
  port: z.coerce.number().int('端口必须是整数').min(1, '端口不能为 0'),
});

function DemoForm({ onSubmit }: { onSubmit: (values: z.infer<typeof schema>) => void }) {
  const form = useZodForm(schema, { defaultValues: { name: '', port: 7788 } });
  return (
    <form onSubmit={form.handleSubmit((values) => onSubmit(values))} noValidate>
      <FormField form={form} name="name" label="名称" required>
        {(field) => <Input {...field} />}
      </FormField>
      <FormField form={form} name="port" label="端口">
        {(field) => <Input {...field} type="number" />}
      </FormField>
      <Button type="submit" variant="primary">
        保存
      </Button>
    </form>
  );
}

describe('FormField', () => {
  it('显示 zod 校验错误，通过后提交转换过的值', async () => {
    const onSubmit = vi.fn();
    const user = userEvent.setup();
    render(<DemoForm onSubmit={onSubmit} />);

    await user.click(screen.getByRole('button', { name: '保存' }));
    expect(await screen.findByText('请填写名称')).toBeInTheDocument();
    expect(onSubmit).not.toHaveBeenCalled();

    await user.type(screen.getByLabelText(/名称/), '智谱');
    await user.clear(screen.getByLabelText(/端口/));
    await user.type(screen.getByLabelText(/端口/), '0');
    await user.click(screen.getByRole('button', { name: '保存' }));
    expect(await screen.findByText('端口不能为 0')).toBeInTheDocument();

    await user.clear(screen.getByLabelText(/端口/));
    await user.type(screen.getByLabelText(/端口/), '7788');
    await user.click(screen.getByRole('button', { name: '保存' }));
    expect(onSubmit).toHaveBeenCalledWith({ name: '智谱', port: 7788 });
  });
});
