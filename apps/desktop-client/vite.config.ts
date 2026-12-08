/// <reference types="vitest/config" />
import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";
import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import process from "node:process";

const host = process.env.TAURI_DEV_HOST;

/**
 * Dev only: lets the app running in a plain browser find the daemon (plan P2.2). Serves
 * `{url, token}` from `$OFFICE_HOME/run/endpoint.json` (default `~/.virtual-office`) to
 * same-origin requests on the loopback dev server. The Tauri app uses `daemon_endpoint`.
 */
function officeEndpoint(): Plugin {
  return {
    name: "office-endpoint",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/__office/endpoint", async (req, res) => {
        const send = (status: number, body: unknown) => {
          res.statusCode = status;
          res.setHeader("content-type", "application/json");
          res.setHeader("cache-control", "no-store");
          res.end(JSON.stringify(body));
        };
        // Loopback Host only (DNS rebinding), and never to another site's page.
        const hostHeader = req.headers.host ?? "";
        if (!/^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?$/.test(hostHeader)) {
          return send(403, { error: "loopback only" });
        }
        const site = req.headers["sec-fetch-site"];
        if (site && site !== "same-origin" && site !== "none") {
          return send(403, { error: "same-origin only" });
        }
        const home = process.env.OFFICE_HOME || join(homedir(), ".virtual-office");
        try {
          const raw = await readFile(join(home, "run", "endpoint.json"), "utf8");
          const parsed = JSON.parse(raw) as { url?: string; token?: string };
          if (!parsed.url || !parsed.token) {
            return send(503, { error: "endpoint.json is incomplete; is the daemon starting?" });
          }
          return send(200, { url: parsed.url, token: parsed.token });
        } catch {
          return send(503, {
            error: `The office service is not running. Start it with: cargo run -p office-daemon -- serve --dev (looked in ${home})`,
          });
        }
      });
    },
  };
}

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [solid(), officeEndpoint()],
  // Workers are ES modules (the SharedWorker data layer, plan P2.2 and spike S2).
  worker: { format: "es" as const },
  // Vitest runs the unit tests in src/; the Playwright suites in e2e/ run with `pnpm test:ui`.
  test: { include: ["src/**/*.test.{ts,tsx}"] },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
