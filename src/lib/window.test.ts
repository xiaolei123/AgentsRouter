import { beforeEach, describe, expect, it, vi } from 'vitest';

const isTauriMock = vi.hoisted(() => ({ value: true }));
const setEffectsMock = vi.hoisted(() => vi.fn(async () => {}));
const setThemeMock = vi.hoisted(() => vi.fn(async () => {}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  isTauri: () => isTauriMock.value,
}));

vi.mock('@tauri-apps/api/window', () => ({
  Effect: { Acrylic: 'acrylic', UnderWindowBackground: 'underWindowBackground' },
  getCurrentWindow: () => ({ setTheme: setThemeMock, setEffects: setEffectsMock }),
}));

import { enableNativeGlass, isMacOS } from '@/lib/window';

/** 设置测试用的 UA 与 userAgentData（jsdom 默认不带这些字段）。 */
function stubNavigator(userAgent: string, userAgentData?: { platform?: string }) {
  Object.defineProperty(window.navigator, 'userAgent', { value: userAgent, configurable: true });
  Object.defineProperty(window.navigator, 'userAgentData', {
    value: userAgentData,
    configurable: true,
  });
}

const WIN11_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36';
const MAC_UA = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/17.4 Safari/605.1.15';
const LINUX_UA = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36';

describe('enableNativeGlass 原生窗口材质', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    isTauriMock.value = true;
    stubNavigator(LINUX_UA);
  });

  it('Windows 11 应用 Acrylic', async () => {
    stubNavigator(WIN11_UA, { platform: 'Windows' });
    const { userAgentData } = navigator as Navigator & { userAgentData?: { getHighEntropyValues?: unknown } };
    (userAgentData as unknown as { getHighEntropyValues: (hints: string[]) => Promise<{ platformVersion: string }> })
      .getHighEntropyValues = async () => ({ platformVersion: '15.0.0' });

    await expect(enableNativeGlass('dark', false)).resolves.toBe(true);
    expect(setEffectsMock).toHaveBeenCalledWith({ effects: ['acrylic'] });
    expect(setThemeMock).toHaveBeenCalledWith('dark');
  });

  it('macOS 应用「窗口后方模糊」', async () => {
    stubNavigator(MAC_UA);

    await expect(enableNativeGlass('light', true)).resolves.toBe(true);
    expect(setEffectsMock).toHaveBeenCalledWith({ effects: ['underWindowBackground'] });
    // followSystem 时主题交还系统。
    expect(setThemeMock).toHaveBeenCalledWith(null);
  });

  it('其他平台不启用原生材质', async () => {
    stubNavigator(LINUX_UA);

    await expect(enableNativeGlass('dark', false)).resolves.toBe(false);
    expect(setEffectsMock).not.toHaveBeenCalled();
  });

  it('浏览器预览（非外壳）降级为不启用', async () => {
    isTauriMock.value = false;
    stubNavigator(MAC_UA);

    await expect(enableNativeGlass('dark', false)).resolves.toBe(false);
    expect(setEffectsMock).not.toHaveBeenCalled();
  });

  it('isMacOS 按 UA 判定', () => {
    stubNavigator(MAC_UA);
    expect(isMacOS()).toBe(true);
    stubNavigator(WIN11_UA);
    expect(isMacOS()).toBe(false);
  });
});
