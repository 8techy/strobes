/**
 * Global UI state.
 *
 * Deliberately thin: the Rust side is the source of truth for connection,
 * engine and safety state, so this mostly caches the last known values and
 * exposes actions that refresh them.
 */

import { create } from "zustand";

import * as api from "./api";
import type {
  CatalogSummary,
  ConnectionStatus,
  Dtc,
  EcuScanResult,
  Effect,
  EngineStatus,
  LampInfo,
  LampVisualState,
  Preflight,
  Protocol,
  VehicleInfo,
} from "./types";

interface StrobeState {
  // Connection
  status: ConnectionStatus | null;
  vehicle: VehicleInfo | null;
  connecting: boolean;
  /** Last error, shown as a banner rather than thrown away. */
  error: string | null;

  // Diagnostics
  ecus: EcuScanResult[];
  dtcs: Dtc[];
  preflight: Preflight | null;

  // Catalog
  catalogs: CatalogSummary[];
  lamps: LampInfo[];

  // Effects
  effects: Effect[];
  engine: EngineStatus | null;
  /** Live lamp brightness, driven by engine step events. */
  lampVisuals: LampVisualState;

  setError: (error: string | null) => void;
  refreshStatus: () => Promise<void>;
  connect: (protocol: Protocol, host: string, port?: number) => Promise<void>;
  disconnect: () => Promise<void>;
  scanEcus: () => Promise<void>;
  loadDtcs: () => Promise<void>;
  runPreflight: () => Promise<void>;
  loadCatalogs: () => Promise<void>;
  chooseCatalog: (path: string) => Promise<void>;
  /** Load the chassis catalog that matches a protocol (or the live session). */
  ensureCatalog: (protocol?: Protocol) => Promise<boolean>;
  loadLamps: () => Promise<void>;
  loadEffects: () => Promise<void>;
  refreshEngine: () => Promise<void>;
  /** Signal lamps (brake, turn, reverse, hazard) accepted this session. */
  signalsConfirmed: boolean;
  confirmSignals: () => Promise<void>;
  applyLampVisual: (lamp: number, level: number) => void;
  clearLampVisuals: () => void;
}

/** Runs an action, routing any failure into the error banner. */
async function guarded(action: () => Promise<void>, set: (error: string) => void) {
  try {
    await action();
  } catch (e) {
    set(e instanceof Error ? e.message : String(e));
  }
}

export const useStore = create<StrobeState>((set, get) => ({
  status: null,
  vehicle: null,
  connecting: false,
  error: null,
  ecus: [],
  dtcs: [],
  preflight: null,
  catalogs: [],
  lamps: [],
  effects: [],
  engine: null,
  lampVisuals: {},

  setError: (error) => set({ error }),

  refreshStatus: async () => {
    await guarded(
      async () => set({ status: await api.connectionStatus() }),
      (error) => set({ error }),
    );
  },

  connect: async (protocol, host, port) => {
    set({ connecting: true, error: null, signalsConfirmed: false });
    try {
      const vehicle = await api.connectVehicle(protocol, host, port);
      set({ vehicle });
      await get().refreshStatus();
      // Recover when connect raced ahead of catalog load, or an older session
      // left the car up without a chassis catalog.
      if (!get().status?.catalogId) {
        await get().ensureCatalog(protocol);
      }
      await get().loadLamps();
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    } finally {
      set({ connecting: false });
    }
  },

  disconnect: async () => {
    await guarded(async () => {
      await api.disconnectVehicle();
      // Clear everything that only makes sense for a live connection.
      set({
        vehicle: null,
        ecus: [],
        dtcs: [],
        preflight: null,
        engine: null,
        lampVisuals: {},
        signalsConfirmed: false,
      });
      await get().refreshStatus();
    }, (error) => set({ error }));
  },

  scanEcus: async () => {
    await guarded(
      async () => set({ ecus: await api.scanEcus() }),
      (error) => set({ error }),
    );
  },

  loadDtcs: async () => {
    await guarded(
      async () => set({ dtcs: await api.readDtcs() }),
      (error) => set({ error }),
    );
  },

  runPreflight: async () => {
    await guarded(
      async () => set({ preflight: await api.runSafetyPreflight() }),
      (error) => set({ error }),
    );
  },

  loadCatalogs: async () => {
    await guarded(
      async () => set({ catalogs: await api.listCatalogs() }),
      (error) => set({ error }),
    );
  },

  chooseCatalog: async (path) => {
    await guarded(async () => {
      await api.loadCatalog(path);
      // A new catalog builds a new engine, which starts unconfirmed.
      set({ signalsConfirmed: false, preflight: null });
      await get().refreshStatus();
      await get().loadLamps();
    }, (error) => set({ error }));
  },

  ensureCatalog: async (protocol) => {
    const status = get().status;
    if (status?.catalogId && status.engineReady) {
      return true;
    }

    let available = get().catalogs;
    if (available.length === 0) {
      await get().loadCatalogs();
      available = get().catalogs;
    }

    const needleRaw = protocol ?? (status?.protocol as Protocol | null) ?? null;
    if (!needleRaw) {
      return false;
    }
    const needle = needleRaw === "isotp" ? "iso-tp" : needleRaw;
    const catalog =
      available
        .filter((c) => c.chassisId !== "SIM")
        .find((c) => c.transport.toLowerCase() === needle.toLowerCase()) ?? null;

    if (!catalog) {
      set({
        error:
          available.length === 0
            ? "No chassis catalogs found. Check that catalog/chassis is next to the app."
            : `No ${needleRaw.toUpperCase()} chassis catalog is available.`,
      });
      return false;
    }

    await get().chooseCatalog(catalog.path);
    const next = get().status;
    return Boolean(next?.catalogId && next.engineReady);
  },

  loadLamps: async () => {
    await guarded(
      async () => set({ lamps: await api.listLamps() }),
      (error) => set({ error }),
    );
  },

  loadEffects: async () => {
    await guarded(
      async () => set({ effects: await api.listEffects() }),
      (error) => set({ error }),
    );
  },

  refreshEngine: async () => {
    await guarded(
      async () => set({ engine: await api.engineStatus() }),
      (error) => set({ error }),
    );
  },

  signalsConfirmed: false,

  confirmSignals: async () => {
    await guarded(async () => {
      await api.setSafetyCriticalConfirmed(true);
      set({ signalsConfirmed: true });
    }, (error) => set({ error }));
  },

  applyLampVisual: (lamp, level) =>
    set((state) => ({ lampVisuals: { ...state.lampVisuals, [lamp]: level } })),

  clearLampVisuals: () => set({ lampVisuals: {} }),
}));
