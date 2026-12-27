import type { ZodTypeAny, z } from 'zod';
import {
  type ControllerRenderProps,
  type ControllerFieldState,
  type FieldValues,
  type Path,
  type UseFormProps,
  type UseFormReturn,
  Controller,
  useForm,
} from 'react-hook-form';
import { zodResolver } from '@hookform/resolvers/zod';
import { useId, type ReactNode } from 'react';
import { Field } from '@/components/ui/Field';

/** 用 zod schema 驱动的表单。 */
export function useZodForm<S extends ZodTypeAny>(schema: S, props?: Omit<UseFormProps<z.infer<S>>, 'resolver'>) {
  return useForm<z.infer<S>>({ ...props, resolver: zodResolver(schema) });
}

export type ZodForm<S extends ZodTypeAny> = UseFormReturn<z.infer<S>>;

export interface FormFieldProps<TFieldValues extends FieldValues> {
  form: UseFormReturn<TFieldValues>;
  name: Path<TFieldValues>;
  label: ReactNode;
  hint?: ReactNode;
  required?: boolean;
  trailing?: ReactNode;
  className?: string;
  /** 渲染控件；把 `field` 展开到控件上，并使用给出的 `id` 关联标签。 */
  children: (
    field: ControllerRenderProps<TFieldValues, Path<TFieldValues>> & { id: string },
    state: ControllerFieldState,
  ) => ReactNode;
}

/** 把 react-hook-form 的字段与标签、错误提示接在一起。 */
export function FormField<TFieldValues extends FieldValues>({
  form,
  name,
  label,
  hint,
  required,
  trailing,
  className,
  children,
}: FormFieldProps<TFieldValues>) {
  const id = useId();
  return (
    <Controller
      control={form.control}
      name={name}
      render={({ field, fieldState }) => (
        <Field
          htmlFor={id}
          label={label}
          hint={hint}
          error={fieldState.error?.message}
          required={required}
          trailing={trailing}
          className={className}
        >
          {children({ ...field, id }, fieldState)}
        </Field>
      )}
    />
  );
}
