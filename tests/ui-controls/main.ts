import { mount } from 'svelte';
import './styles.css';
import Harness from './Harness.svelte';

if (new URLSearchParams(location.search).get('panel') === 'diagnostics-shell') {
  await import('./diagnostic-jobs-fixture');
}

mount(Harness, { target: document.getElementById('app')! });
