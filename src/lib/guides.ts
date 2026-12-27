// 分客户端接入指引的文案与动态字段。地址、密钥与模型名随当前设置变化。
import { t } from '@/i18n/zh';

export type GuideId = 'zcode' | 'codex' | 'claude-code' | 'openai-compatible';

export interface GuideContext {
  /** 不带 /v1 的接口地址，例如 `http://127.0.0.1:7788`。 */
  baseUrl: string;
  /** 出口访问密钥。 */
  accessKey: string;
  /** 是否要求访问密钥。 */
  requireAccessKey: boolean;
  /** 当前公开模型名。 */
  models: string[];
}

export interface GuideStep {
  title: string;
  detail?: string;
  code?: string;
}

export interface ClientGuide {
  id: GuideId;
  title: string;
  /** 应使用的协议。 */
  protocol: string;
  /** 要填写的地址。 */
  address: string;
  /** 密钥填法。 */
  keyHint: string;
  /** 可用模型名说明。 */
  modelHint: string;
  steps: GuideStep[];
  note?: string;
}

/** 带 `/v1` 的基地址。 */
export function baseUrlWithV1(baseUrl: string): string {
  return `${baseUrl.replace(/\/+$/, '')}/v1`;
}

function modelListText(models: string[]): string {
  return models.length > 0 ? models.join('、') : '（暂无可用模型，请先接入厂商并刷新模型）';
}

function keyValue(ctx: GuideContext): string {
  return ctx.requireAccessKey ? ctx.accessKey : 'any-non-empty-key';
}

/** 按当前接入信息生成四份客户端指引。 */
export function buildGuides(ctx: GuideContext): ClientGuide[] {
  const baseV1 = baseUrlWithV1(ctx.baseUrl);
  const keyFill =
    ctx.requireAccessKey ? `${t('connect.keyUseAccessKey')}（${ctx.accessKey}）` : t('connect.keyAnyNonEmpty');
  const modelsText = modelListText(ctx.models);
  const exampleModel = ctx.models[0] ?? '<模型名>';
  const key = keyValue(ctx);

  return [
    {
      id: 'codex',
      title: 'Codex',
      protocol: 'Responses',
      address: baseV1,
      keyHint: keyFill,
      modelHint: modelsText,
      steps: [
        {
          title: '确认协议与地址',
          detail: `Codex 使用 Responses 协议；接口地址填 ${baseV1}，密钥填出口访问密钥。`,
        },
        {
          title: '编辑 Codex 配置文件',
          detail: '打开 ~/.codex/config.toml（Windows 为 %USERPROFILE%\\.codex\\config.toml），加入或修改以下内容：',
          code: `model = "${exampleModel}"
model_provider = "agentsrouter"

[model_providers.agentsrouter]
name = "AgentsRouter"
base_url = "${baseV1}"
env_key = "AGENTS_ROUTER_API_KEY"
wire_api = "responses"`,
        },
        {
          title: '设置密钥环境变量',
          detail: `把出口访问密钥写入环境变量 AGENTS_ROUTER_API_KEY（当前值：${ctx.requireAccessKey ? ctx.accessKey : '可填任意非空内容'}）：`,
          code: `# PowerShell\n$env:AGENTS_ROUTER_API_KEY = "${key}"\n# 永久生效（新开终端后）\nsetx AGENTS_ROUTER_API_KEY "${key}"`,
        },
        {
          title: '重启 Codex 并选择模型',
          detail: `重新打开 Codex，模型选择列表中的公开模型名（${modelsText}）都可以直接使用。`,
        },
      ],
      note: '不要把其他厂商的密钥填进 Codex；切换厂商由出口在后台自动完成。',
    },
    {
      id: 'claude-code',
      title: 'Claude Code',
      protocol: 'Messages',
      address: ctx.baseUrl,
      keyHint: keyFill,
      modelHint: modelsText,
      steps: [
        {
          title: '确认协议与地址',
          detail: `Claude Code 使用 Anthropic Messages 协议；通过环境变量把接口地址设为 ${ctx.baseUrl}（不要带 /v1），鉴权密钥填出口访问密钥。`,
        },
        {
          title: '设置环境变量',
          detail: '在启动 Claude Code 的终端里设置以下环境变量：',
          code: `# PowerShell\n$env:ANTHROPIC_BASE_URL = "${ctx.baseUrl}"\n$env:ANTHROPIC_AUTH_TOKEN = "${key}"\n\n# macOS / Linux\nexport ANTHROPIC_BASE_URL="${ctx.baseUrl}"\nexport ANTHROPIC_AUTH_TOKEN="${key}"`,
        },
        {
          title: '指定模型（可选）',
          detail: `把模型设为列表中的公开模型名（${modelsText}），也可以启动后在 Claude Code 里用 /model 选择：`,
          code: `$env:ANTHROPIC_MODEL = "${exampleModel}"`,
        },
        {
          title: '启动并验证',
          detail: '运行 claude，发送一条消息确认可以收到回复；用 /status 可以核对当前的接口地址。',
        },
      ],
      note: '如果终端里同时设置了 ANTHROPIC_API_KEY，请先取消它，避免和 ANTHROPIC_AUTH_TOKEN 冲突。',
    },
    {
      id: 'zcode',
      title: 'ZCode',
      protocol: 'Anthropic Messages',
      address: ctx.baseUrl,
      keyHint: keyFill,
      modelHint: modelsText,
      steps: [
        {
          title: '新增自定义供应商',
          detail: '在 ZCode 中打开供应商/模型设置，新增一个自定义供应商，类型选择 Anthropic Messages。',
        },
        {
          title: '填写地址与密钥',
          detail: `名称填 AgentsRouter；接口地址（Base URL）填 ${ctx.baseUrl}；API Key 填出口访问密钥。`,
          code: `名称：AgentsRouter\n协议：Anthropic Messages\n接口地址：${ctx.baseUrl}\nAPI Key：${key}`,
        },
        {
          title: '添加模型',
          detail: `把公开模型名加入该供应商的模型列表（${modelsText}）。`,
        },
        {
          title: '保存并验证',
          detail: '保存供应商并切换为当前使用，新建对话发送一条消息确认收到回复。',
        },
      ],
      note: `如果只用 OpenAI 兼容方式接入，也可以在 ZCode 里选 Chat Completions 类型，接口地址填 ${baseV1}、协议选 Responses 时填同一基地址。`,
    },
    {
      id: 'openai-compatible',
      title: '通用 OpenAI 兼容客户端',
      protocol: 'Chat Completions',
      address: baseV1,
      keyHint: keyFill,
      modelHint: modelsText,
      steps: [
        {
          title: '确认协议与地址',
          detail: `通用 OpenAI 兼容客户端使用 Chat Completions 协议；接口地址填 ${baseV1}，密钥填出口访问密钥。`,
        },
        {
          title: '填写供应商配置',
          detail: '在客户端的模型供应商设置中新增 OpenAI 兼容供应商：',
          code: `提供商类型：OpenAI 兼容 / Chat Completions\nAPI Base（Base URL）：${baseV1}\nAPI Key：${key}`,
        },
        {
          title: '填写模型名',
          detail: `模型名填公开模型名（${modelsText}），不要填上游厂商的原始模型名。`,
        },
        {
          title: '发送测试消息',
          detail: '保存后发送一条消息确认收到回复。若客户端支持 Responses 协议，也可以把 Base URL 填同一地址使用 /responses。',
        },
      ],
      note: '任何遵循 OpenAI Chat Completions 协议的客户端都可以这样接入，无需针对不同厂商分别配置。',
    },
  ];
}
