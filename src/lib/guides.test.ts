import { describe, expect, it } from 'vitest';
import { baseUrlWithV1, buildGuides } from '@/lib/guides';

const context = {
  baseUrl: 'http://127.0.0.1:7788',
  accessKey: 'sk-ar-0123456789abcdef0123456789abcdef',
  requireAccessKey: true,
  models: ['coding', 'm'],
};

describe('接入指引文案', () => {
  it('四份指引的文案快照（修改文案时同步更新快照与真机验证记录）', () => {
    expect(buildGuides(context)).toMatchSnapshot();
  });

  it('关闭密钥校验后每份指引都说明可填任意非空内容，且不泄露真实密钥', () => {
    const guides = buildGuides({ ...context, requireAccessKey: false });
    expect(guides.map((guide) => guide.id)).toEqual([
      'codex',
      'claude-code',
      'zcode',
      'openai-compatible',
    ]);
    for (const guide of guides) {
      expect(guide.keyHint).toContain('可填任意非空内容');
      const serialized = JSON.stringify(guide);
      expect(serialized).not.toContain(context.accessKey);
      expect(serialized).toContain('any-non-empty-key');
    }
  });

  it('带 /v1 的基地址不会重复追加', () => {
    expect(baseUrlWithV1('http://127.0.0.1:7788')).toBe('http://127.0.0.1:7788/v1');
    expect(baseUrlWithV1('http://127.0.0.1:7788/')).toBe('http://127.0.0.1:7788/v1');
  });

  it('没有模型时给出提示文案而不是留空', () => {
    const guides = buildGuides({ ...context, models: [] });
    for (const guide of guides) {
      expect(guide.modelHint).toContain('暂无可用模型');
    }
  });
});
