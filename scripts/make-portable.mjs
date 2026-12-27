// 生成便携版压缩包：target/release/bundle/AgentsRouter_<version>_x64-portable.zip
// 用法：先执行 `npm run tauri build`，再执行 `node scripts/make-portable.mjs`。
import { spawnSync } from 'node:child_process';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const conf = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'));
const version = conf.version;
const candidates = ['target/release/AgentsRouter.exe', 'target/release/agents-router.exe'];
const source = candidates.map((path) => join(root, path)).find((path) => existsSync(path));

if (!source) {
  console.error('找不到发布版可执行文件，请先运行 npm run tauri build');
  process.exit(1);
}

const bundleDir = join(root, 'target', 'release', 'bundle');
mkdirSync(bundleDir, { recursive: true });
const staging = join(bundleDir, '.portable-staging');
rmSync(staging, { recursive: true, force: true });
mkdirSync(staging, { recursive: true });
copyFileSync(source, join(staging, 'AgentsRouter.exe'));
writeFileSync(
  join(staging, '使用说明.txt'),
  [
    `AgentsRouter ${version} 便携版`,
    '',
    '1. 直接双击 AgentsRouter.exe 运行，无需安装。',
    '2. 需要 WebView2 运行时（Windows 11 已内置；Windows 10 如缺少请安装 Microsoft Edge WebView2 Runtime）。',
    '3. 数据目录：%APPDATA%\\com.agentsrouter.desktop（配置、日志与模型资料）。',
    '4. 关闭窗口只是最小化到托盘；彻底退出请右键托盘图标选择“退出”。',
    '5. 首次启动会自动生成出口访问密钥并启动本地出口（默认 http://127.0.0.1:7788）。',
    '',
  ].join('\r\n'),
  'utf8',
);

const zipPath = join(bundleDir, `AgentsRouter_${version}_x64-portable.zip`);
if (existsSync(zipPath)) rmSync(zipPath);
// 优先使用 Windows 自带的 bsdtar（System32	ar.exe，支持 zip）；PATH 里的 GNU tar 不认盘符与 zip。
const systemRoot = process.env.SystemRoot ?? process.env.windir ?? 'C:\Windows';
const windowsTar = join(systemRoot, 'System32', 'tar.exe');
const tarCommand = existsSync(windowsTar) ? windowsTar : 'tar';
const result = spawnSync(tarCommand, ['-a', '-c', '-f', zipPath, '-C', staging, '.'], {
  stdio: 'inherit',
});
if (result.status !== 0) {
  console.error('打包便携版失败：需要系统自带 tar（Windows 10 1803+ 已内置）');
  process.exit(1);
}
rmSync(staging, { recursive: true, force: true });
const size = (statSync(zipPath).size / 1024 / 1024).toFixed(1);
console.log(`便携版已生成：${zipPath}（${size} MB）`);
