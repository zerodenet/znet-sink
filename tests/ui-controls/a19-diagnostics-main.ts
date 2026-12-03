import './styles.css';
import { mount } from 'svelte';
import Fixture from './A19DiagnosticsFixture.svelte';
import './diagnostic-jobs-fixture';
mount(Fixture,{target:document.getElementById('app')!});
