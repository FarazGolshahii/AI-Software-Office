/* @refresh reload */
import './screens/dev/diagnostics';
import { render } from 'solid-js/web';
import './design/fonts';
import './design/tokens.css';
import './design/base.css';
import './components/ui/ui.css';
import './components/product/product.css';
import './components/shell/shell.css';
import App from './App';
import { startOffice } from './stores/office';
import { applyTheme } from './stores/ui';

// Paint in the right palette before the first frame, then connect to the office service.
applyTheme();
startOffice();

render(() => <App />, document.getElementById('root') as HTMLElement);
// Startup measurement point (spike S1; the QA "cold launch to interactive" row).
performance.mark('app-mounted');
