// 一键复制：外壳里走 Rust 命令写系统剪贴板，浏览器里退回到 Clipboard API。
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
