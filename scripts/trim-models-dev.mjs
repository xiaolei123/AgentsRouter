// 把 models.dev 的完整 api.json 裁剪成 AgentsRouter 内置的离线快照。
//
// 用法：
//   node scripts/trim-models-dev.mjs [输入 api.json] [输出 data/models-dev.json]
// 不传输入时直接下载 https://models.dev/api.json。
//
// 只保留：上下文窗口、最大输出、工具调用、图片输入、推理五项能力，以及预置
// 厂商对应的 provider（外加 OpenRouter 作为跨厂商并集的补充）。
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const input = process.argv[2];
const output = resolve(process.argv[3] ?? resolve(root, 'data/models-dev.json'));
const SOURCE = 'https://models.dev/api.json';

/** 需要保留的 provider：与预置的 models_dev_provider 对应，外加 openrouter 补充跨厂商信息。 */
const PROVIDERS = [
  'zhipuai',
  'zai',
  'deepseek',
  'moonshotai',
  'alibaba-cn',
  'volcengine',
  'minimax-cn',
  'stepfun',
  'siliconflow-cn',
  'openai',
  'anthropic',
  'google',
  'xai',
  'openrouter',
];

let raw;
if (input) {
  raw = JSON.parse(readFileSync(input, 'utf8'));
} else {
  const response = await fetch(SOURCE);
  if (!response.ok) throw new Error(`下载 ${SOURCE} 失败: HTTP ${response.status}`);
  raw = await response.json();
}

function trimModel(model) {
  const context = model?.limit?.context;
  const output = model?.limit?.output;
  const entry = {};
  if (Number.isFinite(context) && context > 0) entry.context = Math.round(context);
  if (Number.isFinite(output) && output > 0) entry.output = Math.round(output);
  if (typeof model?.tool_call === 'boolean') entry.tool_call = model.tool_call;
  const vision = Array.isArray(model?.modalities?.input) && model.modalities.input.includes('image');
  if (vision || model?.attachment === true) entry.vision = true;
  else if (model?.attachment === false || Array.isArray(model?.modalities?.input)) entry.vision = false;
  if (typeof model?.reasoning === 'boolean') entry.reasoning = model.reasoning;
  return Object.keys(entry).length > 0 ? entry : null;
}

const providers = {};
let total = 0;
for (const id of PROVIDERS) {
  const provider = raw[id];
  if (!provider?.models) {
    console.warn(`跳过不存在的 provider: ${id}`);
    continue;
  }
  const models = {};
  for (const [modelId, model] of Object.entries(provider.models)) {
    const trimmed = trimModel(model);
    if (trimmed) models[modelId] = trimmed;
  }
  providers[id] = { models };
  total += Object.keys(models).length;
}

const snapshot = {
  source: SOURCE,
  fetched_at: new Date().toISOString().slice(0, 10),
  providers,
};
mkdirSync(dirname(output), { recursive: true });
const text = JSON.stringify(snapshot);
writeFileSync(output, text + '\n');
console.log(`wrote ${output}: ${Object.keys(providers).length} providers, ${total} models, ${(text.length / 1024).toFixed(1)} KiB`);
