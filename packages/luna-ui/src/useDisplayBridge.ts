import { useSyncExternalStore } from "react";

import type {
  DisplayBridge,
  DisplaySnapshot,
} from "./bridge";

export function useDisplayBridge(bridge: DisplayBridge): DisplaySnapshot {
  return useSyncExternalStore(
    (onStoreChange) => bridge.subscribe(onStoreChange),
    () => bridge.getSnapshot(),
    () => bridge.getSnapshot(),
  );
}
