import type { KernelDownloadProgress, KernelInstallStage, KernelInstallProgress, KernelLocalSwitchResult } from '../../src/lib/types/kernel-version';
const downloads = new Set<(progress: KernelDownloadProgress) => void>();
const stages = new Set<(progress: KernelInstallProgress) => void>();
let guideKernelExists = false;
let localExecutablePath = '/fixture/zero';
let localInstalledVersion: string | null = null;
let localRunningVersion: string | null = null;
const guideFixture = () => new URLSearchParams(location.search).get('panel') === 'desktop-guide';
const scenario = () => new URLSearchParams(location.search).get('scenario');

export const getFixtureKernelState = () => ({
  executablePath: localExecutablePath,
  runningVersion: localRunningVersion ?? '0.0.17-rc.1',
  installedVersion: localInstalledVersion ?? (scenario() === 'version-mismatch' ? '0.0.18-dev.1' : '0.0.17-rc.1'),
});

export const detectKernelVersion = async () => ({
  version: guideFixture() ? (guideKernelExists ? '0.0.16' : null) : getFixtureKernelState().installedVersion,
  source: 'cli',
  executablePath: localExecutablePath,
  executableExists: true,
});
export const getKernelUpgradeRecoveryStatus = async () => ({
  blocked: false,
  canRestoreBackup: false,
});
export const recoverInterruptedKernelUpgrade = async () => ({
  recovered: false,
  restoredFiles: false,
  restoredConfig: false,
  message: '当前没有需要恢复的中断升级记录',
});
export const listKernelVersions = async () => {
  if (scenario() === 'list-error') throw { message:'发布服务器暂不可用' };
  return { versions:[{ version:'0.0.16', channel:'stable', assetDownloadUrl:'https://example.test/zero.tar.gz', prerelease:false }] };
};
export const onDownloadProgress = async (callback: (progress: KernelDownloadProgress) => void) => {
  downloads.add(callback); return () => { downloads.delete(callback); };
};
export const onInstallProgress = async (callback: (progress: KernelInstallProgress) => void) => {
  stages.add(callback); return () => { stages.delete(callback); };
};
export const switchLocalKernel = async (executablePath: string): Promise<KernelLocalSwitchResult> => {
  window.dispatchEvent(new CustomEvent('fixture-local-switch', { detail: executablePath }));
  if (executablePath.includes('broken')) {
    throw { code: 'kernel_switch_failed', message: '切换内核失败，已自动恢复原内核和运行状态：所选文件不是受支持的 Zero 内核' };
  }
  const version = executablePath === localExecutablePath ? '0.0.18-reloaded' : '0.0.18-local';
  localExecutablePath = executablePath;
  localInstalledVersion = version;
  localRunningVersion = version;
  return {
    success: true,
    executablePath,
    version,
    restarted: true,
    message: `已切换并重启至本地内核 v${version}`,
  };
};
export const installKernelVersion = async (version: string) => {
  window.dispatchEvent(new Event('fixture-install-request'));
  for (const callback of downloads) callback({ version, bytesDownloaded:100, bytesTotal:100, percent:100 });
  return new Promise((resolve, reject) => {
    const stage = (event: Event) => {
      for (const callback of stages) callback({ version, stage:(event as CustomEvent<KernelInstallStage>).detail });
    };
    window.addEventListener('fixture-install-stage', stage);
    window.addEventListener('fixture-install-finish', (event) => {
      window.removeEventListener('fixture-install-stage', stage);
      if ((event as CustomEvent).detail === 'failure') reject({ code:'kernel_upgrade_failed', message:'新内核启动失败，已恢复原版本和连接。备份保存在 /fixture/backup' });
      else { guideKernelExists = true; resolve({ success:true, version, executablePath:'/fixture/zero', checksumVerified:true, channel:'stable', message:'installed' }); }
    }, { once:true });
  });
};
