import { invoke } from "@tauri-apps/api/core";
import type {
  BoardSummary,
  DailySchedule,
  EngineerStatus,
  Filters,
  LapRecord,
  LapTrace,
  Leaderboard,
  MonitorInfo,
  OnlineMe,
  PersonalBest,
  ResultEntry,
  SessionSummary,
  ShareStatus,
  Snapshot,
  Status,
  TrackMap,
  UploadState,
} from "./types";

export const api = {
  getSnapshot: () => invoke<Snapshot>("get_snapshot"),
  getStatus: () => invoke<Status>("get_status"),
  latestRelease: () => invoke<{ version: string; notes: string }>("latest_release"),
  getConfig: () => invoke<unknown>("get_config"),
  saveConfig: (config: unknown) => invoke<void>("save_config", { config }),
  setEditMode: (enabled: boolean) => invoke<void>("set_edit_mode", { enabled }),
  setOverlayVisible: (visible: boolean) => invoke<void>("set_overlay_visible", { visible }),
  setDemoMode: (enabled: boolean) => invoke<void>("set_demo_mode", { enabled }),
  setShortcut: (action: "edit" | "visibility", accelerator: string) =>
    invoke<void>("set_shortcut", { action, accelerator }),
  listMonitors: () => invoke<MonitorInfo[]>("list_monitors"),
  getPreviewSnapshot: () => invoke<Snapshot>("get_preview_snapshot"),
  listSessions: (opts: { track?: string | null; car?: string | null; limit?: number; offset?: number } = {}) =>
    invoke<SessionSummary[]>("list_sessions", opts),
  listLaps: (sessionId: number) => invoke<LapRecord[]>("list_laps", { sessionId }),
  listTrackLaps: (track: string, car?: string | null, validOnly = false, limit = 200) =>
    invoke<LapRecord[]>("list_track_laps", { track, car, validOnly, limit }),
  getLapTrace: (lapId: number) => invoke<LapTrace>("get_lap_trace", { lapId }),
  personalBests: () => invoke<PersonalBest[]>("personal_bests"),
  getFilters: () => invoke<Filters>("get_filters"),
  getTrackMap: (track: string) => invoke<TrackMap | null>("get_track_map", { track }),
  deleteLap: (lapId: number) => invoke<void>("delete_lap", { lapId }),
  deleteSession: (sessionId: number) => invoke<void>("delete_session", { sessionId }),
  sessionResults: (sessionId: number) => invoke<ResultEntry[]>("session_results", { sessionId }),
  dailyRaces: (force = false) => invoke<DailySchedule>("daily_races", { force }),
  onlineRegister: (displayName: string | null) => invoke<OnlineMe>("online_register", { displayName }),
  onlineMe: () => invoke<OnlineMe>("online_me"),
  onlineSetDisplayName: (displayName: string | null) => invoke<OnlineMe>("online_set_display_name", { displayName }),
  onlineDeleteData: () => invoke<void>("online_delete_data"),
  uploadLaps: (lapIds: number[]) => invoke<number>("upload_laps", { lapIds }),
  lapUploadStates: () => invoke<UploadState[]>("lap_upload_states"),
  removeLapUpload: (lapId: number) => invoke<void>("remove_lap_upload", { lapId }),
  liveShareStart: () => invoke<ShareStatus>("live_share_start"),
  liveShareStop: () => invoke<void>("live_share_stop"),
  liveShareStatus: () => invoke<ShareStatus | null>("live_share_status"),
  liveShareOpen: () => invoke<void>("live_share_open"),
  engineerShareStart: () => invoke<EngineerStatus>("engineer_share_start"),
  engineerShareStop: () => invoke<void>("engineer_share_stop"),
  engineerShareStatus: () => invoke<EngineerStatus | null>("engineer_share_status"),
  engineerShareOpen: () => invoke<void>("engineer_share_open"),
  leaderboard: (query: {
    track: string;
    carClass: string;
    car?: string | null;
    sessionType?: string | null;
    gameVersion?: number | null;
    limit?: number;
    offset?: number;
  }) => invoke<Leaderboard>("leaderboard", { query }),
  leaderboardBoards: () => invoke<BoardSummary[]>("leaderboard_boards"),
  carLiveries: () => invoke<string[]>("car_liveries"),
  rankedLapTrace: (remoteId: string) => invoke<LapTrace>("ranked_lap_trace", { remoteId }),
};
