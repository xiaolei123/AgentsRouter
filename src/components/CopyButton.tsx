import { useEffect, useRef, useState } from 'react';
import { Check, Copy } from 'lucide-react';
import { Button, type ButtonProps } from '@/components/ui/Button';
import { Tip } from '@/components/ui/Tooltip';
import { copyToClipboard } from '@/lib/clipboard';
import { t } from '@/i18n/zh';

export interface CopyButtonProps {
  /** 要写入剪贴板的文本。 */
  text: string;
  /** 无障碍名称（未复制时）。 */
  label: string;
  /** 复制成功后短暂显示的提示。 */
  copiedLabel?: string;
  variant?: ButtonProps['variant'];
  size?: ButtonProps['size'];
  /** 是否显示文字（否则只显示图标）。 */
  showText?: boolean;
  disabled?: boolean;
  className?: string;
}

/** 一键复制按钮：成功后短暂显示“已复制”。 */
export function CopyButton({
  text,
  label,
  copiedLabel = t('common.copied'),
  variant = 'ghost',
  size = 'sm',
  showText = false,
  disabled = false,
  className,
}: CopyButtonProps) {
  const [copied, setCopied] = useState(false);
  const [failed, setFailed] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(
    () => () => {
      if (timer.current) clearTimeout(timer.current);
    },
    [],
  );

  const handleCopy = async () => {
    try {
      await copyToClipboard(text);
      setFailed(false);
      setCopied(true);
      if (timer.current) clearTimeout(timer.current);
      timer.current = setTimeout(() => setCopied(false), 1500);
    } catch {
      setFailed(true);
      setCopied(false);
    }
  };

  const icon = copied ? <Check aria-hidden /> : <Copy aria-hidden />;
  const content = showText ? (
    <>
      {icon}
      {copied ? copiedLabel : label}
    </>
  ) : (
    icon
  );

  return (
    <Tip content={failed ? '复制失败' : copied ? copiedLabel : label}>
      <Button
        type="button"
        variant={variant}
        size={size}
        className={className}
        aria-label={copied ? `${label}（${copiedLabel}）` : label}
        disabled={disabled}
        onClick={() => void handleCopy()}
      >
        {content}
      </Button>
    </Tip>
  );
}
