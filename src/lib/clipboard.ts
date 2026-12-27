// 读写剪贴板：外壳里走 Rust 命令，浏览器里退回到 Clipboard API。
import { api } from '@/lib/api';
import { runningInShell } from '@/lib/shell';

export async function copyToClipboard(text: string): Promise<void> {
  if (runningInShell()) {
    await api.copyText(text);
    return;
  }
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }
  throw { code: 'clipboard', message: '当前环境不支持写入剪贴板' };
}

export async function readClipboardText(): Promise<string> {
  if (runningInShell()) {
    return api.readText();
  }
  if (typeof navigator !== 'undefined' && navigator.clipboard?.readText) {
    return navigator.clipboard.readText();
  }
  throw { code: 'clipboard', message: '当前环境不支持读取剪贴板' };
}
