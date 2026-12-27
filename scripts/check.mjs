// 统一检查：Rust 与前端的所有质量门禁，任何一步失败立即退出。
// 用法：node scripts/check.mjs [--skip-rust|--skip-ui|--skip-build]
import { spawnSync } from 'node:child_process';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const args = new Set(process.argv.slice(2));
const isWindows = process.platform === 'win32';
const npm = isWindows ? 'npm.cmd' : 'npm';

/** @type {Array<{ name: string, cmd: string, argv: string[], skip?: boolean }>} */
const steps = [
  { name: 'Rust 格式', cmd: 'cargo', argv: ['fmt', '--all', '--', '--check'], skip: args.has('--skip-rust') },
  { name: 'Rust clippy', cmd: 'cargo', argv: ['clippy', '--workspace', '--all-targets', '--', '-D', 'warnings'], skip: args.has('--skip-rust') },
  { name: 'Rust 测试', cmd: 'cargo', argv: ['test', '--workspace'], skip: args.has('--skip-rust') },
  { name: '前端 lint', cmd: npm, argv: ['run', '-s', 'lint'], skip: args.has('--skip-ui') },
  { name: '前端类型检查', cmd: npm, argv: ['run', '-s', 'typecheck'], skip: args.has('--skip-ui') },
  { name: '前端测试', cmd: npm, argv: ['run', '-s', 'test'], skip: args.has('--skip-ui') },
  { name: '前端构建', cmd: npm, argv: ['run', '-s', 'build'], skip: args.has('--skip-ui') || args.has('--skip-build') },
  { name: '规格覆盖审计', cmd: process.execPath, argv: ['scripts/check-spec-coverage.mjs'], skip: false },
];

const started = Date.now();
const failed = [];
for (const step of steps) {
  if (step.skip) {
    console.log(`\n—  ${step.name}（跳过）`);
    continue;
  }
  console.log(`\n▶  ${step.name}`);
  const t0 = Date.now();
  const result = spawnSync(step.cmd, step.argv, { cwd: root, stdio: 'inherit', shell: isWindows });
  const seconds = ((Date.now() - t0) / 1000).toFixed(1);
  if (result.status !== 0) {
    failed.push(step.name);
    console.error(`✗  ${step.name} 失败（${seconds}s）`);
    break;
  }
  console.log(`✓  ${step.name}（${seconds}s）`);
}

const total = ((Date.now() - started) / 1000).toFixed(1);
if (failed.length > 0) {
  console.error(`\n检查未通过：${failed.join('、')}；总耗时 ${total}s`);
  process.exit(1);
}
console.log(`\n全部检查通过（${total}s）`);
