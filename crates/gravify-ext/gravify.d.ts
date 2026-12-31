// Type definitions for gravify Extension API v1.
// Reference this file from your TypeScript project or via:
//   /// <reference path="../../crates/gravify-ext/gravify.d.ts" />

declare namespace Gravify {
  export type Permission =
    | "playback.read"
    | "playback.control"
    | "ui.commands"
    | "ui.menus"
    | "ui.pages"
    | "ui.toasts"
    | "theme.write"
    | "storage.local"
    | `net.fetch:${string}`;

  export interface Disposable {
    dispose(): void;
  }

  export interface ExtensionContext {
    readonly extensionId: string;
    readonly apiVersion: 1;
  }

  export interface CommandDefinition {
    id: string;
    title: string;
    shortcut?: string;
    button?: "navigation" | "player";
    run(): void | Promise<void>;
  }

  export type MenuTarget = "track" | "album" | "artist" | "playlist" | "player";

  export interface MenuContext {
    target: MenuTarget;
    /** On `target: "player"`, scrubbed to `null` unless `playback.read` is granted. */
    uri?: string | null;
    id?: string | null;
    name?: string | null;
  }

  export interface MenuItemDefinition {
    id: string;
    target: MenuTarget;
    label: string;
    when?: "single" | "multiple" | "saved" | "unsaved" | "playing" | "paused";
    run(context: MenuContext): void | Promise<void>;
  }

  export type Align = "start" | "center" | "end" | "stretch";
  export type TextStyle = "heading" | "subheading" | "body" | "muted" | "monospace";
  export type ButtonVariant = "primary" | "secondary" | "ghost";

  export interface RowNode {
    type: "row";
    gap?: number;
    align?: Align;
    children?: UiNode[];
  }

  export interface ColumnNode {
    type: "column";
    gap?: number;
    align?: Align;
    children?: UiNode[];
  }

  export interface TextNode {
    type: "text";
    text: string;
    style?: TextStyle;
  }

  export interface ImageNode {
    type: "image";
    /** Spotify image hash or `spotify:image:<hash>`. Arbitrary URLs and file paths are rejected. */
    spotifyId: string;
    alt?: string;
    width?: number;
    height?: number;
  }

  export interface ButtonNode {
    type: "button";
    id: string;
    label: string;
    variant?: ButtonVariant;
    disabled?: boolean;
  }

  export interface ListItem {
    id: string;
    title: string;
    subtitle?: string;
    /** Optional Spotify image hash or `spotify:image:<hash>`. */
    image?: string;
    trailing?: string;
  }

  export interface ListNode {
    type: "list";
    items: ListItem[];
  }

  export interface InputNode {
    type: "input";
    id: string;
    value?: string;
    placeholder?: string;
    label?: string;
    disabled?: boolean;
  }

  export type UiNode =
    | RowNode
    | ColumnNode
    | TextNode
    | ImageNode
    | ButtonNode
    | ListNode
    | InputNode;

  export type PageAction =
    | { type: "buttonClick"; id: string }
    | { type: "inputChange"; id: string; value: string }
    | { type: "listSelect"; id: string };

  export interface PageDefinition {
    id: string;
    title: string;
    icon?: string;
    render(): UiNode;
    onAction?(action: PageAction): UiNode | void | Promise<UiNode | void>;
  }

  export type ThemeTokenValue = string | number;

  export interface ThemeDefinition {
    id: string;
    name: string;
    /** Hex colors (`#RGB`, `#RRGGBB`, `#RRGGBBAA`; opaque primary tokens require alpha >= 0xCC) or numeric sizes (`0..=32` for `radius.*`/`spacing.*`, `0..=64` otherwise). */
    tokens: Record<string, ThemeTokenValue>;
  }

  export type RepeatMode = "off" | "track" | "context";

  export interface TrackInfo {
    uri: string;
    id: string;
    name: string;
    artists: string[];
    album: string;
    albumId?: string | null;
    imageId?: string | null;
    durationMs: number;
    explicit: boolean;
  }

  export interface PlaybackState {
    isPlaying: boolean;
    volume: number;
    shuffle: boolean;
    repeat: RepeatMode;
    positionMs: number;
  }

  export interface QueueSummary {
    current: TrackInfo | null;
    upcoming: TrackInfo[];
  }

  export type PositionSyncReason = "seek" | "trackChange" | "playStateChange";

  export interface PositionSync {
    positionMs: number;
    durationMs: number;
    reason: PositionSyncReason;
  }

  export interface EventMap {
    trackChange: TrackInfo | null;
    playbackChange: PlaybackState;
    queueChange: QueueSummary;
    positionSync: PositionSync;
  }

  export type ToastLevel = "info" | "success" | "warning" | "error";

  export interface ToastOptions {
    message: string;
    level?: ToastLevel;
    durationMs?: number;
  }

  export type HttpMethod = "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD";

  export interface FetchOptions {
    method?: HttpMethod;
    headers?: Record<string, string>;
    body?: string;
  }

  export interface FetchResponse {
    readonly status: number;
    readonly ok: boolean;
    readonly headers: Record<string, string>;
    text(): string;
    json<T = unknown>(): T;
  }

  export interface Api {
    readonly apiVersion: 1;
    readonly extensionId: string;

    /** Returns true only if the permission is known and granted to this extension. */
    hasPermission(permission: string): boolean;

    readonly commands: {
      /** Requires `ui.commands`. */
      register(command: CommandDefinition): Disposable;
      /** Requires `ui.commands`. */
      unregister(id: string): void;
    };

    readonly menus: {
      /** Requires `ui.menus`. */
      register(item: MenuItemDefinition): Disposable;
      /** Requires `ui.menus`. */
      unregister(id: string): void;
    };

    readonly pages: {
      /** Requires `ui.pages`. */
      register(page: PageDefinition): Disposable;
      /** Requires `ui.pages`. */
      unregister(id: string): void;
      /** Pushes a new declarative tree for a registered page. Requires `ui.pages`. */
      setContent(pageId: string, root: UiNode): void;
    };

    readonly themes: {
      /** Requires `theme.write`. */
      register(theme: ThemeDefinition): Disposable;
      /** Requires `theme.write`. */
      unregister(id: string): void;
    };

    readonly events: {
      /** Requires `playback.read`. Returns an unsubscribe function. */
      on<K extends keyof EventMap>(
        event: K,
        handler: (payload: EventMap[K]) => void | Promise<void>
      ): () => void;
      /** Requires `playback.read`. */
      off<K extends keyof EventMap>(
        event: K,
        handler: (payload: EventMap[K]) => void | Promise<void>
      ): void;
    };

    readonly playback: {
      /** Requires `playback.read`. */
      getTrack(): TrackInfo | null;
      /** Requires `playback.read`. */
      getState(): PlaybackState | null;
      /** Requires `playback.read`. */
      getQueue(): QueueSummary | null;

      /** Requires `playback.control`. */
      play(): void;
      /** Requires `playback.control`. */
      pause(): void;
      /** Requires `playback.control`. */
      togglePlay(): void;
      /** Requires `playback.control`. */
      next(): void;
      /** Requires `playback.control`. */
      previous(): void;
      /** Requires `playback.control`. */
      seek(positionMs: number): void;
      /** Requires `playback.control`. Volume must be in `0.0..=1.0`. */
      setVolume(volume: number): void;
      /** Requires `playback.control`. */
      setShuffle(enabled: boolean): void;
      /** Requires `playback.control`. */
      setRepeat(mode: RepeatMode): void;
      /** Requires `playback.control`. URI must be `spotify:track:<id>` or `spotify:episode:<id>`. */
      addToQueue(uri: string): void;
    };

    readonly storage: {
      /** Requires `storage.local`. */
      get<T = unknown>(key: string): T | undefined;
      /** Requires `storage.local`. Enforces quota and writes atomically. */
      set(key: string, value: unknown): void;
      /** Requires `storage.local`. */
      remove(key: string): boolean;
      /** Requires `storage.local`. */
      keys(): string[];
      /** Requires `storage.local`. */
      clear(): void;
    };

    readonly toasts: {
      /** Requires `ui.toasts`. */
      show(options: string | ToastOptions): void;
    };

    readonly net: {
      /**
       * HTTPS request to a host explicitly declared via `net.fetch:<host>`.
       * Loopback, private IPs, HTTP, and Spotify hosts are refused (including redirects).
       */
      fetch(url: string, options?: FetchOptions): Promise<FetchResponse>;
    };

    readonly log: {
      debug(message: string): void;
      info(message: string): void;
      warn(message: string): void;
      error(message: string): void;
    };
  }
}

declare const gravify: Gravify.Api;
