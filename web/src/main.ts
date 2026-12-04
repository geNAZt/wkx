import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import DcaPopoutWindow from './lib/components/views/DcaPopoutWindow.svelte';

const target = document.getElementById('app');
if (!target) {
  throw new Error('Root element #app not found');
}

const isDcaWindow = new URLSearchParams(window.location.search).get('dca_window') === '1';
mount(isDcaWindow ? DcaPopoutWindow : App, { target });
