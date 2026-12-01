// Typed wrappers around the Tauri commands defined in src-tauri/src/commands.rs.
import { invoke } from "@tauri-apps/api/core";

export interface PackInfo {
  id: string;
  name: string;
  author: string;
  description: string;
  license: string;
}

export interface Settings {
  enabled: boolean;
  volume: number;
  stereo_width: number;
  pitch_jitter_cents: number;
  volume_jitter: number;
  room: string;
  pack_id: string;
  rules: Rule[];
  start_with_windows: boolean;
}

export type Condition =
  | { when: "always" }
  | { when: "mic_in_use" }
  | { when: "no_headphones" }
  | { when: "process_is"; arg: string };

export type Action =
  | { then: "mute" }
  | { then: "use_pack"; arg: string };

export interface Rule {
  condition: Condition;
  action: Action;
  enabled: boolean;
}

export interface AppStateDto {
  settings: Settings;
  packs: PackInfo[];
  current_pack: PackInfo;
  context: Record<string, string>;
  muted_by_rules: boolean;
}

export interface ContextDto {
  mic_in_use: boolean;
  foreground_process: string | null;
  headphones: boolean | null;
  muted_by_rules: boolean;
  pack_override: string | null;
}

export const api = {
  getAppState: () => invoke<AppStateDto>("get_app_state"),
  setEnabled: (enabled: boolean) => invoke<void>("set_enabled", { enabled }),
  setVolume: (volume: number) => invoke<void>("set_volume", { volume }),
  setStereoWidth: (width: number) => invoke<void>("set_stereo_width", { width }),
  setJitter: (pitchCents: number, volumeJitter: number) =>
    invoke<void>("set_jitter", { pitchCents, volumeJitter }),
  setRoom: (room: string) => invoke<void>("set_room", { room }),
  listPacks: () => invoke<PackInfo[]>("list_packs"),
  setPack: (packId: string) => invoke<void>("set_pack", { packId }),
  previewKey: (group: string) => invoke<void>("preview_key", { group }),
  getRules: () => invoke<Rule[]>("get_rules"),
  setRules: (rules: Rule[]) => invoke<void>("set_rules", { rules }),
  getContext: () => invoke<ContextDto>("get_context"),
  setStartWithWindows: (enabled: boolean) =>
    invoke<void>("set_start_with_windows", { enabled }),
};
