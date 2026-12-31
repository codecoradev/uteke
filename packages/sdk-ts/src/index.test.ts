import { describe, expect, test } from "bun:test";
import { UtekeClient, UtekeError, type FetchLike } from "./index";

const BASE = "https://api.uteke.test";

interface Call {
  url: string;
  init: RequestInit;
}

function stub(responses: Array<{ status: number; body: string }>): {
  calls: Call[];
  fetch: FetchLike;
} {
  const calls: Call[] = [];
  let i = 0;
  const fetch = (async (url: any, init: any) => {
    calls.push({ url: String(url), init: init as RequestInit });
    const spec = responses[Math.min(i++, responses.length - 1)];
    return new Response(spec.body, {
      status: spec.status,
      headers: { "Content-Type": "application/json" },
    });
  }) as FetchLike;
  return { calls, fetch };
}

function jsonRes(status: number, body: unknown): { status: number; body: string } {
  return { status, body: JSON.stringify(body) };
}

const MEMORY = {
  id: "6f1b2c34-0000-4000-8000-000000000001",
  namespace: "default",
  content: "hello",
  tags: ["a"],
  metadata: {},
  memory_type: "fact",
  importance: 0.5,
  pinned: false,
  content_type: "text",
  slug: null,
  source: null,
  source_type: null,
  access_count: 0,
  recall_count: 0,
  last_accessed: null,
  deprecated: false,
  valid_from: null,
  valid_until: null,
  created_at: "2025-01-01T00:00:00Z",
  updated_at: "2025-01-01T00:00:00Z",
  source_hash: null,
  author: null,
  created_by_key_id: null,
  deprecated_at: null,
  author_type: null,
};

function makeClient(fetch: FetchLike, workspace?: string): UtekeClient {
  return new UtekeClient({ baseUrl: BASE, apiKey: "sk-test", fetch, workspace });
}

describe("happy paths", () => {
  test("remember: URL, method, auth header, body serialization", async () => {
    const { calls, fetch } = stub([jsonRes(200, MEMORY)]);
    const c = makeClient(fetch);
    const m = await c.remember({ content: "hello", tags: ["a"] });
    expect(m.id).toBe(MEMORY.id);
    expect(calls.length).toBe(1);
    expect(calls[0].url).toBe(`${BASE}/remember`);
    expect((calls[0].init as any).method).toBe("POST");
    const headers = new Headers(calls[0].init.headers as any);
    expect(headers.get("Authorization")).toBe("Bearer sk-test");
    expect(headers.get("Content-Type")).toBe("application/json");
    expect(JSON.parse(calls[0].init.body as string)).toEqual({
      content: "hello",
      tags: ["a"],
    });
  });

  test("recall: results and next_cursor passthrough", async () => {
    const { calls, fetch } = stub([
      jsonRes(200, {
        results: [{ id: "x", content: "hi", score: 0.9 }],
        next_cursor: "cur-2",
      }),
    ]);
    const c = makeClient(fetch);
    const r = await c.recall({ query: "hi", limit: 5, cursor: "cur-1" });
    expect(r.results.length).toBe(1);
    expect((r.results[0] as any).score).toBe(0.9);
    expect(r.next_cursor).toBe("cur-2");
    expect(calls[0].url).toBe(`${BASE}/recall`);
    expect(JSON.parse(calls[0].init.body as string).cursor).toBe("cur-1");
  });

  test("search: POST /search with query body", async () => {
    const { calls, fetch } = stub([jsonRes(200, { results: [MEMORY] })]);
    const c = makeClient(fetch);
    const r = await c.search({ query: "hello", limit: 3 });
    expect(r.results[0].content).toBe("hello");
    expect(calls[0].url).toBe(`${BASE}/search`);
    expect(JSON.parse(calls[0].init.body as string)).toEqual({
      query: "hello",
      limit: 3,
    });
  });

  test("recent: GET with limit query param, no body", async () => {
    const { calls, fetch } = stub([jsonRes(200, [MEMORY])]);
    const c = makeClient(fetch);
    const r = await c.recent({ limit: 10 });
    expect(Array.isArray(r)).toBe(true);
    expect(calls[0].url).toBe(`${BASE}/recent?limit=10`);
    expect((calls[0].init as any).method).toBe("GET");
    expect((calls[0].init as any).body).toBeUndefined();
  });

  test("forget: DELETE /forget?id=", async () => {
    const { calls, fetch } = stub([
      jsonRes(200, { forgotten: "6f1b2c34-0000-4000-8000-000000000001" }),
    ]);
    const c = makeClient(fetch);
    const id = "6f1b2c34-0000-4000-8000-000000000001";
    const r = await c.forget(id);
    expect(r.forgotten).toBe(id);
    expect(calls[0].url).toBe(`${BASE}/forget?id=${id}`);
    expect((calls[0].init as any).method).toBe("DELETE");
  });

  test("listRooms: GET /room/list", async () => {
    const { calls, fetch } = stub([
      jsonRes(200, {
        rooms: [
          {
            room_id: "r1",
            namespace: "default",
            title: "Room One",
            created_at: "2025-01-01T00:00:00Z",
          },
        ],
        total: 1,
        has_more: false,
      }),
    ]);
    const c = makeClient(fetch);
    const r = await c.listRooms();
    expect(r.rooms[0].room_id).toBe("r1");
    expect(calls[0].url).toBe(`${BASE}/room/list`);
  });

  test("createRoom: POST /room/create (201)", async () => {
    const { calls, fetch } = stub([jsonRes(201, { id: "r1", slug: "room-one" })]);
    const c = makeClient(fetch);
    const r = await c.createRoom({ room_id: "r1", title: "Room One" });
    expect(r.id).toBe("r1");
    expect(r.slug).toBe("room-one");
    expect(calls[0].url).toBe(`${BASE}/room/create`);
    expect(JSON.parse(calls[0].init.body as string)).toEqual({
      room_id: "r1",
      title: "Room One",
    });
  });

  test("roomRemember: POST /room/remember", async () => {
    const { calls, fetch } = stub([jsonRes(200, MEMORY)]);
    const c = makeClient(fetch);
    const m = await c.roomRemember({ room_id: "r1", content: "hello" });
    expect(m.id).toBe(MEMORY.id);
    expect(calls[0].url).toBe(`${BASE}/room/remember`);
    expect(JSON.parse(calls[0].init.body as string).room_id).toBe("r1");
  });

  test("roomRecall: POST /room/recall", async () => {
    const { calls, fetch } = stub([jsonRes(200, { results: [MEMORY] })]);
    const c = makeClient(fetch);
    const r = await c.roomRecall({ room_id: "r1", query: "hello" });
    expect(r.results.length).toBe(1);
    expect(calls[0].url).toBe(`${BASE}/room/recall`);
  });
});

describe("errors", () => {
  test("4xx JSON body → UtekeError with code/message/status", async () => {
    const { fetch } = stub([
      jsonRes(400, { error: "invalid_request", message: "query is empty" }),
    ]);
    const c = makeClient(fetch);
    let err: unknown;
    try {
      await c.recall({ query: "" });
    } catch (e) {
      err = e;
    }
    expect(err).toBeInstanceOf(UtekeError);
    const ue = err as UtekeError;
    expect(ue.code).toBe("invalid_request");
    expect(ue.message).toBe("query is empty");
    expect(ue.status).toBe(400);
  });

  test("non-JSON error body → UtekeError with raw text", async () => {
    const { fetch } = stub([{ status: 502, body: "Bad Gateway" }]);
    const c = makeClient(fetch);
    let err: unknown;
    try {
      await c.recent();
    } catch (e) {
      err = e;
    }
    expect(err).toBeInstanceOf(UtekeError);
    const ue = err as UtekeError;
    expect(ue.status).toBe(502);
    expect(ue.message).toContain("Bad Gateway");
    expect(ue.code).toBe("http_error");
  });

  test("workspace_required propagation", async () => {
    const { fetch } = stub([
      jsonRes(400, {
        error: "workspace_required",
        message: "key has multiple workspaces — pass ?workspace=<id>",
        workspaces: ["w1", "w2"],
      }),
    ]);
    const c = makeClient(fetch);
    let err: unknown;
    try {
      await c.remember({ content: "x" });
    } catch (e) {
      err = e;
    }
    expect(err).toBeInstanceOf(UtekeError);
    expect((err as UtekeError).code).toBe("workspace_required");
    expect((err as UtekeError).status).toBe(400);
  });

  test("workspace option appends ?workspace= to every call", async () => {
    const { calls, fetch } = stub([jsonRes(200, [MEMORY])]);
    const c = makeClient(fetch, "w1");
    await c.recent();
    expect(calls[0].url).toBe(`${BASE}/recent?workspace=w1`);
  });
});
