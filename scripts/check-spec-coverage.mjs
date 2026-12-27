// 校验 docs/spec-coverage.md：11 份规格里每个 Requirement 的每个 Scenario 都有覆盖映射，
// 且没有重复行或空覆盖。作为 `npm run check` 的一步执行。
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
// 变更已归档，场景覆盖审计对照归档后的主规格（openspec/specs）。
const specsRoot = join(root, 'openspec', 'specs');
const coveragePath = join(root, 'docs', 'spec-coverage.md');

function walk(dir) {
  const files = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) files.push(...walk(full));
    else if (entry === 'spec.md') files.push(full);
  }
  return files;
}

const expected = [];
for (const file of walk(specsRoot).sort()) {
  const lines = readFileSync(file, 'utf8').split(/\r?\n/);
  let requirement = null;
  for (const line of lines) {
    const req = /^### Requirement: (.+?)\s*$/.exec(line);
    if (req) {
      requirement = req[1];
      continue;
    }
    const scn = /^#### Scenario: (.+?)\s*$/.exec(line);
    if (scn && requirement) {
      expected.push({
        spec: relative(specsRoot, dirname(file)).split('\\').join('/'),
        requirement,
        scenario: scn[1],
      });
    }
  }
}

const rows = readFileSync(coveragePath, 'utf8').split(/\r?\n/);
const seen = new Map();
const problems = [];
for (const [index, line] of rows.entries()) {
  if (!line.startsWith('|')) continue;
  const cells = line.split('|').map((cell) => cell.trim());
  if (cells.length !== 5) continue;
  const [, requirement, scenario, coverage] = cells;
  if (requirement === '需求' || requirement === '规格' || requirement.startsWith('---')) continue;
  if (scenario === '场景' || scenario.startsWith('---')) continue;
  const key = `${requirement}\u0000${scenario}`;
  if (!coverage) problems.push(`第 ${index + 1} 行覆盖为空：${requirement} / ${scenario}`);
  if (seen.has(key)) problems.push(`重复行：${requirement} / ${scenario}`);
  seen.set(key, coverage);
}

const missing = [];
for (const item of expected) {
  const key = `${item.requirement}\u0000${item.scenario}`;
  if (!seen.has(key)) missing.push(`${item.spec} :: ${item.requirement} / ${item.scenario}`);
}

if (missing.length > 0) {
  console.error(`规格覆盖审计失败：缺少 ${missing.length} 个场景映射：`);
  for (const item of missing) console.error(`  - ${item}`);
  process.exit(1);
}
if (problems.length > 0) {
  console.error('规格覆盖审计失败：');
  for (const item of problems) console.error(`  - ${item}`);
  process.exit(1);
}

const specCount = new Set(expected.map((item) => item.spec)).size;
console.log(
  `规格覆盖审计通过：${specCount} 份规格，${expected.length} 个场景全部有覆盖映射（共 ${seen.size} 行不重复）。`,
);
