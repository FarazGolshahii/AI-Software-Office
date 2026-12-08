// Native bridges (plan P2.1): folder and file pickers, notifications, opening links and saving
// files. Inside Tauri they use the plugins; in a dev browser they fall back to web APIs.

import { inTauri } from '../data/endpoint';

/** Folder picker; null when cancelled or when the browser cannot give a path. */
export async function pickFolder(title = 'Choose a folder', defaultPath?: string): Promise<string | null> {
  if (!inTauri()) return null;
  const { open } = await import('@tauri-apps/plugin-dialog');
  const picked = await open({ directory: true, multiple: false, title, defaultPath });
  return typeof picked === 'string' ? picked : null;
}

/** File picker (references, documents). Paths only inside Tauri. */
export async function pickFiles(title = 'Choose files', extensions?: string[]): Promise<string[]> {
  if (!inTauri()) return [];
  const { open } = await import('@tauri-apps/plugin-dialog');
  const picked = await open({
    multiple: true,
    directory: false,
    title,
    filters: extensions?.length ? [{ name: 'Documents', extensions }] : undefined,
  });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

/** Whether pickers return real paths (false in a dev browser). */
export function canPickPaths(): boolean {
  return inTauri();
}

/**
 * Saves text to a file the person chooses (CSV export, team preset, role template). Inside
 * Tauri the save dialog starts in `defaultDir` when given.
 */
export async function saveTextFile(fileName: string, contents: string, mime = 'text/plain', defaultDir?: string): Promise<boolean> {
  if (inTauri()) {
    // The shell shows the save dialog and writes the file, so the page never names a path.
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<boolean>('save_text_file', { fileName, contents, defaultDir: defaultDir ?? null });
  }
  const blob = new Blob([contents], { type: `${mime};charset=utf-8` });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = fileName;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  return true;
}

/** Opens a web link in the default browser. */
export async function openExternal(url: string): Promise<void> {
  if (!/^https?:\/\//i.test(url)) return;
  if (inTauri()) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
    return;
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}

/** Shows a file or folder in the system file manager. */
export async function revealPath(path: string): Promise<void> {
  if (!inTauri()) return;
  const { revealItemInDir } = await import('@tauri-apps/plugin-opener');
  await revealItemInDir(path);
}

let notifyAllowed: boolean | null = null;

/** A desktop notification, only while the window is in the background. */
export async function notify(title: string, body: string): Promise<void> {
  if (typeof document !== 'undefined' && document.visibilityState === 'visible' && document.hasFocus()) return;
  try {
    if (inTauri()) {
      const n = await import('@tauri-apps/plugin-notification');
      if (notifyAllowed === null) {
        notifyAllowed = await n.isPermissionGranted();
        if (!notifyAllowed) notifyAllowed = (await n.requestPermission()) === 'granted';
      }
      if (notifyAllowed) n.sendNotification({ title, body });
      return;
    }
    if (typeof Notification === 'undefined') return;
    if (Notification.permission === 'default') await Notification.requestPermission();
    if (Notification.permission === 'granted') new Notification(title, { body });
  } catch {
    /* notifications are best effort */
  }
}

/** Copies text; true when it worked. */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** Whether the background service can be stopped from here (the desktop app only). */
export function canQuitService(): boolean {
  return inTauri();
}

/**
 * Stops the background office service through its control channel (`shutdown`). Agents stop at
 * their next step boundary and keep their context. The desktop app starts it again on next launch.
 */
export async function quitService(): Promise<void> {
  if (!inTauri()) throw new Error('Quit the service from the tray, or run: office-daemon ctl shutdown');
  const { invoke } = await import('@tauri-apps/api/core');
  await invoke('quit_service');
}

/** What the desktop shell needs from the page (`report_office_state` in src-tauri). */
export interface OfficeShellState {
  /** The office runs (the tray offers "Pause all") or is paused ("Resume all"). */
  running: boolean;
  /** Settings "Keep working after I close the window"; off pauses the office on close. */
  keepWorking: boolean;
  /** The theme drawn now, so the next window paints the same canvas colour at once. */
  night: boolean;
}

/** Keeps the tray and the close behaviour in step with the office. Desktop app only. */
export async function reportOfficeState(state: OfficeShellState): Promise<void> {
  if (!inTauri()) return;
  try {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('report_office_state', { running: state.running, keepWorking: state.keepWorking, night: state.night });
  } catch {
    /* an older shell without the command: nothing to keep in step */
  }
}
