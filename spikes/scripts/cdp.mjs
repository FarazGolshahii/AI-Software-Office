// Evaluates a JavaScript expression in the page of a WebView2 app started with
// WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port> (spikes S1, S2).
// Usage: node cdp.mjs <port> "<expression>"   Prints the value as JSON.
// Waits up to 20 s for the DevTools endpoint and the page target to appear.
// WebView2 listens on IPv6 loopback ([::1]); 127.0.0.1 may belong to another program, so only
// a page from the app's own origin (tauri.localhost) is accepted.
const [port, expression] = process.argv.slice(2);
const deadline = Date.now() + 20_000;
let page;
while (!page && Date.now() < deadline) {
  for (const host of ['[::1]', '127.0.0.1']) {
    try {
      const targets = await (await fetch(`http://${host}:${port}/json/list`)).json();
      page = targets.find((t) => t.type === 'page' && String(t.url).includes('tauri.localhost'));
      if (page) break;
    } catch {
      // endpoint not up yet, or not a DevTools endpoint
    }
  }
  if (!page) await new Promise((r) => setTimeout(r, 50));
}
if (!page) {
  console.error('no page target on port', port);
  process.exit(1);
}
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = reject;
});
const result = await new Promise((resolve) => {
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id === 1) resolve(msg.result);
  };
  ws.send(
    JSON.stringify({
      id: 1,
      method: 'Runtime.evaluate',
      params: { expression, awaitPromise: true, returnByValue: true },
    }),
  );
});
ws.close();
console.log(JSON.stringify(result?.result?.value ?? result));
