// Spike S2 (plan P0.3, ADR-0011): a SharedWorker that owns the one WebSocket to the daemon
// and fans frames out to every attached page. Throwaway; the real data worker is P2.4.

interface SharedScope {
  onconnect: ((event: MessageEvent) => void) | null;
  isSecureContext: boolean;
  location: { origin: string };
}

type Command =
  | { kind: 'connect'; url: string; token: string }
  | { kind: 'send'; data: string };

const scope = self as unknown as SharedScope;
const ports: MessagePort[] = [];
let socket: WebSocket | null = null;

const broadcast = (message: unknown) => {
  for (const port of ports) port.postMessage(message);
};

scope.onconnect = (event) => {
  const port = event.ports[0];
  ports.push(port);
  port.onmessage = (message: MessageEvent<Command>) => handle(message.data);
  port.postMessage({
    kind: 'attached',
    clients: ports.length,
    origin: scope.location.origin,
    secureContext: scope.isSecureContext,
  });
};

function handle(command: Command) {
  if (command.kind === 'connect') {
    if (socket) {
      broadcast({ kind: 'already-connected', readyState: socket.readyState });
      return;
    }
    const ws = new WebSocket(command.url);
    socket = ws;
    ws.onopen = () => ws.send(JSON.stringify({ type: 'hello', token: command.token }));
    ws.onmessage = (frame) => broadcast({ kind: 'frame', data: String(frame.data) });
    ws.onerror = () => broadcast({ kind: 'error' });
    ws.onclose = (close) => {
      broadcast({ kind: 'closed', code: close.code, reason: close.reason });
      socket = null;
    };
  } else if (command.kind === 'send') {
    socket?.send(command.data);
  }
}
