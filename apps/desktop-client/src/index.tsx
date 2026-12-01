/* @refresh reload */
import './screens/dev/diagnostics';
import { render } from 'solid-js/web';
import './design/fonts';
import './design/tokens.css';
import './design/base.css';
import App from './App';

render(() => <App />, document.getElementById('root') as HTMLElement);
// Startup measurement point (spike S1; the QA "cold launch to interactive" row).
performance.mark('app-mounted');
