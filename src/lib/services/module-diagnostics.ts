import { toolDiagnostics } from 'virtual:znet-tool-diagnostics';
import { moduleCatalog, productName } from 'virtual:znet-product-metadata';
import { readRegisteredModules } from '$lib/features/diagnostics/registry';
import { getAppConfig, getCoreProcessStatus } from '$lib/services/core';
import { guiState } from '$lib/services/gui-state.svelte';
import { collectModules, type ModuleStatus } from '$lib/features/diagnostics/model';

export function getModuleDiagnostics() {
  return collectModules([
    ...toolDiagnostics,
    {
      id: 'runtime-host',
      title: '内核托管',
      async read(): Promise<ModuleStatus> {
        const process = await getCoreProcessStatus();
        const host = process.host;
        return {
          id: 'runtime-host',
          title: '内核托管',
          state: host?.operation ? 'busy' : process.state === 'running' ? 'ready' : process.state === 'failed' ? 'error' : 'idle',
          summary: `进程状态：${process.state}`,
          error: host?.lastError ?? process.lastError,
          facts: [
            { label: '期望运行', value: host ? host.desiredRunning ? '是' : '否' : '未知' },
            { label: '当前操作', value: host?.operation ?? '无' },
            { label: '托管代次', value: host ? String(host.generation) : '未知' },
          ],
        };
      },
    },
    {
      id: 'configuration',
      title: '配置状态',
      async read(): Promise<ModuleStatus> {
        const app = await getAppConfig();
        return {
          id: 'configuration',
          title: '配置状态',
          state: app.activeProxyConfigId ? 'ready' : 'idle',
          summary: app.activeProxyConfigId ? `当前活动配置：${app.activeProxyConfigId}` : '未选中活动配置',
          facts: [
            { label: 'Schema 版本', value: `v${app.schemaVersion}` },
            { label: '本地代理', value: `${app.systemProxy.localProxy.host}:${app.systemProxy.localProxy.port}` },
          ],
        };
      },
    },
  ], [
    {
      id: 'product',
      title: '产品组合',
      state: 'ready',
      summary: productName,
      facts: moduleCatalog.map((tool) => ({ label: tool.title, value: '已编译' })),
    },
    ...guiState.moduleDiagnostics(),
    ...readRegisteredModules(moduleCatalog).filter((module) => !toolDiagnostics.some((source) => source.id === module.id)),
  ]);
}
