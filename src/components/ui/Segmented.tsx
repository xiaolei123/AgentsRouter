import { cn, focusRing } from '@/lib/cn';

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
}

export interface SegmentedProps<T extends string> {
  /** 无障碍分组名称。 */
  ariaLabel: string;
  options: ReadonlyArray<SegmentedOption<T>>;
  value: T;
  onChange: (value: T) => void;
  className?: string;
}

/** macOS 分段控件：用于筛选或范围切换，保持原生 button + aria-pressed 语义。 */
export function Segmented<T extends string>({ ariaLabel, options, value, onChange, className }: SegmentedProps<T>) {
  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={cn('inline-flex items-center gap-0.5 rounded-[8px] bg-fill p-0.5', className)}
    >
      {options.map((option) => {
        const active = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(option.value)}
            className={cn(
              'inline-flex h-7 items-center justify-center whitespace-nowrap rounded-[6px] px-3 text-sm font-medium outline-none',
              'transition-[background-color,color,box-shadow] duration-150 ease-fluid',
              active ? 'material-control text-label shadow-control' : 'text-label-2 hover:text-label',
              focusRing,
            )}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
