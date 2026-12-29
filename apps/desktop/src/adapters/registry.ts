import { DemoBackendAdapter } from "./demo-adapter";
import { isTauriRuntime, TauriIpcAdapter } from "./tauri-ipc";
import type { BackendAdapter } from "./types";

export type AdapterMode = "demo" | "tauri-ipc";

export function defaultAdapterMode(): AdapterMode {
  return isTauriRuntime() ? "tauri-ipc" : "demo";
}

export function createBackendAdapter(mode: AdapterMode): BackendAdapter {
  if (mode === "tauri-ipc") {
    return new TauriIpcAdapter();
  }
  return new DemoBackendAdapter();
}
