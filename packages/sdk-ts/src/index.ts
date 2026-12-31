/**
 * uteke-sdk — thin zero-dependency REST client for the Uteke Cloud API.
 *
 * MCP stays the primary interface; this SDK is the convenience layer for
 * plain-HTTP callers. Endpoints mirror the cloud server routes
 * (crates/server/src/http_memory.rs, http_rooms_docs.rs):
 *
 *   POST   /remember              → memory object
 *   POST   /recall                → { results: [...], next_cursor? }
 *   POST   /search                → { results: [...] }
 *   GET    /recent                → memory[]
 *   DELETE /forget?id=<uuid>      → { "forgotten": "<id>" }
 *   POST   /room/create           → 201 { id, slug }
 *   GET    /room/list             → { rooms: [...] }
 *   POST   /room/remember         → memory object
 *   POST   /room/recall           → { results: [...] }
 *   DELETE /room/delete?room_id= → { deleted, room_id, unlinked_memories }
 *
 * Auth: `Authorization: Bearer <api-key-or-token>` on every call.
 * Errors: `{"error": "code", "message": "..."}` (cloud error_body shape)
 * with HTTP 4xx/5xx → thrown as `UtekeError`.
 */

/** A memory as returned by the server (mem_json shape). */
export interface Memory {
  id: string;
  namespace: string;
  content: string;
  tags: string[];
  metadata: Record<string, unknown>;
  memory_type: string;
  importance: number;
  pinned: boolean;
  content_type: string;
  slug: string | null;
  source: string | null;
  source_type: string | null;
  access_count: number;
  recall_count: number;
  last_accessed: string | null;
  deprecated: boolean;
  valid_from: string | null;
  valid_until: string | null;
  created_at: string;
  updated_at: string;
  source_hash: string | null;
  author: string | null;
  created_by_key_id: string | null;
  deprecated_at: string | null;
  author_type: string | null;
  /** Optional extras the server may attach (e.g. rooms, score). */
  [key: string]: unknown;
}

export interface RoomSummary {
  room_id: string;
  namespace: string;
  title: string | null;
  created_at: string;
  memory_count?: number;
  [key: string]: unknown;
}

export interface RoomListResult {
  rooms: RoomSummary[];
  total?: number;
  has_more?: boolean;
  next_offset?: number;
}

export interface RecallResult {
  results: Array<Record<string, unknown> & { score?: number }>;
  next_cursor?: string;
}

/** POST /remember body. */
export interface RememberInput {
  content: string;
  tags?: string[];
  metadata?: Record<string, unknown>;
  importance?: number;
  type?: string;
  author?: string;
  author_type?: string;
  [key: string]: unknown;
}

export interface RecallInput {
  query: string;
  limit?: number;
  min_score?: number;
  metadata?: Record<string, unknown>;
  cursor?: string;
  [key: string]: unknown;
}

export interface SearchInput {
  query: string;
  limit?: number;
  [key: string]: unknown;
}

export interface RecentOptions {
  limit?: number;
  offset?: number;
  [key: string]: unknown;
}

export interface CreateRoomInput {
  room_id: string;
  title?: string;
}

export interface RoomRememberInput {
  room_id: string;
  content: string;
  tags?: string[];
  metadata?: Record<string, unknown>;
  [key: string]: unknown;
}

export interface RoomRecallInput {
  room_id: string;
  query: string;
  limit?: number;
  [key: string]: unknown;
}

/** Typed error parsed from the server's `{"error": code, "message": ...}` body. */
export class UtekeError extends Error {
  readonly code: string;
  readonly status: number;
  readonly body: unknown;

  constructor(code: string, message: string, status: number, body: unknown) {
    super(message);
    this.name = "UtekeError";
    this.code = code;
    this.status = status;
    this.body = body;
  }
}

export interface UtekeClientOptions {
  /** Server base URL, e.g. `https://api.uteke.cloud`. */
  baseUrl: string;
  /** Bearer token / API key. */
  apiKey: string;
  /** Injectable fetch (defaults to global fetch) — for tests. */
  fetch?: typeof fetch;
  /** Optional workspace id — passed as `?workspace=<id>` on every call. */
  workspace?: string;
}

const JSON_HEADERS: Record<string, string> = {
  "Content-Type": "application/json",
  Accept: "application/json",
};

type FetchLike = typeof fetch;

export class UtekeClient {
  private readonly baseUrl: string;
  private readonly apiKey: string;
  private readonly fetchImpl: FetchLike;
  private readonly workspace?: string;

  constructor(opts: UtekeClientOptions) {
    if (!opts.baseUrl) throw new TypeError("baseUrl is required");
    if (!opts.apiKey) throw new TypeError("apiKey is required");
    this.baseUrl = opts.baseUrl.replace(/\/+$/, "");
    this.apiKey = opts.apiKey;
    this.fetchImpl = opts.fetch ?? fetch;
    this.workspace = opts.workspace;
  }

  /** POST /remember → memory object. */
  remember(input: RememberInput): Promise<Memory> {
    return this.requestJson<Memory>("POST", "/remember", { body: input });
  }

  /** POST /recall → { results, next_cursor? }. */
  recall(input: RecallInput): Promise<RecallResult> {
    return this.requestJson<RecallResult>("POST", "/recall", { body: input });
  }

  /** POST /search — keyword search. */
  search(input: SearchInput): Promise<{ results: Memory[] }> {
    return this.requestJson<{ results: Memory[] }>("POST", "/search", {
      body: input,
    });
  }

  /** GET /recent — list recent memories. */
  recent(options?: RecentOptions): Promise<Memory[]> {
    return this.requestJson<Memory[]>("GET", "/recent", { query: options });
  }

  /** DELETE /forget?id=<uuid> → { forgotten: <id> }. */
  forget(id: string): Promise<{ forgotten: string }> {
    return this.requestJson<{ forgotten: string }>("DELETE", "/forget", {
      query: { id },
    });
  }

  /** GET /room/list. */
  listRooms(options?: { limit?: number; offset?: number }): Promise<RoomListResult> {
    return this.requestJson<RoomListResult>("GET", "/room/list", {
      query: options,
    });
  }

  /** POST /room/create → 201 { id, slug }. */
  createRoom(input: CreateRoomInput): Promise<{ id: string; slug: string }> {
    return this.requestJson<{ id: string; slug: string }>(
      "POST",
      "/room/create",
      { body: input },
    );
  }

  /** POST /room/remember → memory object. */
  roomRemember(input: RoomRememberInput): Promise<Memory> {
    return this.requestJson<Memory>("POST", "/room/remember", { body: input });
  }

  /** POST /room/recall → { results, next_cursor? }. */
  roomRecall(input: RoomRecallInput): Promise<RecallResult> {
    return this.requestJson<RecallResult>("POST", "/room/recall", {
      body: input,
    });
  }

  /** DELETE /room/delete?room_id=<id>. */
  deleteRoom(roomId: string): Promise<{
    deleted: boolean;
    room_id: string;
    unlinked_memories: number;
  }> {
    return this.requestJson("DELETE", "/room/delete", {
      query: { room_id: roomId },
    });
  }

  // ── internals ──────────────────────────────────────────────────────

  private async requestJson<T>(
    method: string,
    path: string,
    opts: { body?: unknown; query?: Record<string, unknown> },
  ): Promise<T> {
    const url = new URL(this.baseUrl + path);
    const query = { ...(opts.query ?? {}) };
    if (this.workspace) query.workspace = this.workspace;
    for (const [k, v] of Object.entries(query)) {
      if (v === undefined || v === null) continue;
      url.searchParams.set(k, String(v));
    }

    const init: RequestInit = {
      method,
      headers: {
        ...JSON_HEADERS,
        Authorization: `Bearer ${this.apiKey}`,
      },
    };
    if (opts.body !== undefined) {
      init.body = JSON.stringify(opts.body);
    }

    const res = await this.fetchImpl(url.toString(), init);
    const text = await res.text();

    if (!res.ok) {
      throw parseErrorBody(text, res.status);
    }
    if (text === "") {
      return undefined as T;
    }
    try {
      return JSON.parse(text) as T;
    } catch {
      throw new UtekeError(
        "invalid_response",
        `non-JSON success response: ${text.slice(0, 200)}`,
        res.status,
        text,
      );
    }
  }
}

function parseErrorBody(text: string, status: number): UtekeError {
  try {
    const parsed = JSON.parse(text) as {
      error?: string;
      message?: string;
      code?: string;
    };
    if (typeof parsed?.error === "string") {
      return new UtekeError(
        parsed.code ?? parsed.error,
        parsed.message ?? "request failed",
        status,
        parsed,
      );
    }
  } catch {
    // fall through to raw text
  }
  return new UtekeError(
    "http_error",
    text.slice(0, 500) || `HTTP ${status}`,
    status,
    text,
  );
}

export default UtekeClient;
