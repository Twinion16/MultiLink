import { DemoBackendAdapter } from "./demo-adapter";
import { isTauriRuntime, TauriIpcAdapter } from "./tauri-ipc";
import type { BackendAdapter } from "./types";

export type AdapterMode = "demo" | "tauri-ipc";
export type AdapterFactory = () => BackendAdapter;

export interface AdapterDescriptor {
  mode: AdapterMode;
  label: string;
  description: string;
}

const ADAPTER_DESCRIPTORS: readonly AdapterDescriptor[] = [
  {
    mode: "demo",
    label: "Demo Data Adapter",
    description: "Simulated scenario telemetry for visual verification (no OS modifications).",
  },
  {
    mode: "tauri-ipc",
    label: "Tauri IPC (Rust Service)",
    description: "Real Rust backend & Windows service IPC bridge (unavailable until wired).",
  },
];

const customFactories = new Map<AdapterMode, AdapterFactory>();

export function listAdapterDescriptors(): readonly AdapterDescriptor[] {
  return ADAPTER_DESCRIPTORS;
}

/**
 * Allows injecting or swapping a backend implementation (for example a future
 * IPC v1 adapter or test harness) without modifying UI components or screens.
 */
export function registerBackendAdapterFactory(
  mode: AdapterMode,
  factory: AdapterFactory | null,
): void {
  if (factory === null) {
    customFactories.delete(mode);
    return;
  }
  customFactories.set(mode, factory);
}

export function defaultAdapterMode(): AdapterMode {
  return isTauriRuntime() ? "tauri-ipc" : "demo";
}

export function createBackendAdapter(mode: AdapterMode): BackendAdapter {
  const custom = customFactories.get(mode);
  if (custom) {
    return custom();
  }
  if (mode === "tauri-ipc") {
    return new TauriIpcAdapter();
  }
  return new DemoBackendAdapter();
}
