<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import ProfilesTab from '$lib/components/tabs/ProfilesTab.svelte';
  import { useMobileNavigation } from '$lib/features/mobile/context';
  const navigation = useMobileNavigation();
</script>
<section class="mobile-configuration" aria-label="配置管理">
  <div class="configuration-tools"><Button variant="outline" onclick={() => navigation.open('rules')}>路由与规则集</Button><Button variant="outline" onclick={() => navigation.open('workspace')}>配置编辑</Button></div>
  <div class="configuration-page"><ProfilesTab mobile={true}/></div>
</section>
<style>
 .mobile-configuration { display:flex; flex-direction:column; min-width:0; min-height:0; height:100%; }
 .configuration-tools { display:flex; flex-wrap:wrap; gap:8px; padding:8px 12px; }
 .configuration-tools :global(button) { min-height:44px; padding:8px 12px; color:var(--primary); border:1px solid var(--border); border-radius:9px; }
 .configuration-page { display:flex; flex:1; min-height:0; min-width:0; }
 .configuration-page :global(.profiles-root) { flex:1; min-width:0; padding:8px 12px; }
</style>
