"""unittest suite for uteke_sdk.UtekeClient (stdlib only, no network)."""

from __future__ import annotations

import io
import json
import unittest
import urllib.error
from typing import Any
from unittest import mock

from uteke_sdk import Memory, RecallResult, Room, UtekeClient, UtekeError

BASE = "https://api.uteke.test"

MEMORY: dict[str, Any] = {
    "id": "6f1b2c34-0000-4000-8000-000000000001",
    "namespace": "default",
    "content": "hello",
    "tags": ["a"],
    "metadata": {},
    "memory_type": "fact",
    "importance": 0.5,
    "pinned": False,
    "content_type": "text",
    "slug": None,
    "source": None,
    "source_type": None,
    "access_count": 0,
    "recall_count": 0,
    "last_accessed": None,
    "deprecated": False,
    "valid_from": None,
    "valid_until": None,
    "created_at": "2025-01-01T00:00:00Z",
    "updated_at": "2025-01-01T00:00:00Z",
    "source_hash": None,
    "author": None,
    "created_by_key_id": None,
    "deprecated_at": None,
    "author_type": None,
}


def _response(body: bytes, status: int = 200) -> Any:
    resp = mock.Mock()
    resp.status = status
    resp.read.return_value = body
    resp.__enter__ = mock.Mock(return_value=resp)
    resp.__exit__ = mock.Mock(return_value=False)
    return resp


class RecordingOpener:
    """Injectable opener: records requests, returns canned responses."""

    def __init__(self, responses: list[tuple[int, bytes]]) -> None:
        self.responses = responses
        self.i = 0
        self.requests: list[urllib.request.Request] = []

    def open(self, req: urllib.request.Request, timeout: float | None = None) -> Any:
        self.requests.append(req)
        status, body = self.responses[min(self.i, len(self.responses) - 1)]
        self.i += 1
        if status >= 400:
            raise urllib.error.HTTPError(
                req.full_url, status, "err", {}, io.BytesIO(body)  # type: ignore[arg-type]
            )
        return _response(body, status)


def make_client(responses: list[tuple[int, bytes]], workspace: str | None = None):
    opener = RecordingOpener(responses)
    return UtekeClient(BASE, "sk-test", workspace=workspace, opener=opener), opener


def json_bytes(obj: Any) -> bytes:
    return json.dumps(obj).encode()


class TestHappyPaths(unittest.TestCase):
    def test_remember(self) -> None:
        c, op = make_client([(200, json_bytes(MEMORY))])
        m = c.remember({"content": "hello", "tags": ["a"]})
        self.assertIsInstance(m, Memory)
        self.assertEqual(m.id, MEMORY["id"])
        req = op.requests[0]
        self.assertEqual(req.full_url, f"{BASE}/remember")
        self.assertEqual(req.get_method(), "POST")
        self.assertEqual(req.headers["Authorization"], "Bearer sk-test")
        self.assertEqual(req.headers["Content-type"], "application/json")
        self.assertEqual(json.loads(req.data.decode()), {"content": "hello", "tags": ["a"]})

    def test_recall_next_cursor_passthrough(self) -> None:
        c, op = make_client(
            [(200, json_bytes({"results": [{"id": "x", "score": 0.9}], "next_cursor": "cur-2"}))]
        )
        r = c.recall({"query": "hi", "limit": 5, "cursor": "cur-1"})
        self.assertIsInstance(r, RecallResult)
        self.assertEqual(len(r.results), 1)
        self.assertEqual(r.next_cursor, "cur-2")
        self.assertEqual(op.requests[0].full_url, f"{BASE}/recall")
        self.assertEqual(json.loads(op.requests[0].data.decode())["cursor"], "cur-1")

    def test_search(self) -> None:
        c, op = make_client([(200, json_bytes({"results": [MEMORY]}))])
        r = c.search({"query": "hello", "limit": 3})
        self.assertEqual(r[0].content, "hello")
        self.assertEqual(op.requests[0].full_url, f"{BASE}/search")

    def test_recent(self) -> None:
        c, op = make_client([(200, json_bytes([MEMORY]))])
        r = c.recent(limit=10)
        self.assertIsInstance(r[0], Memory)
        self.assertEqual(op.requests[0].full_url, f"{BASE}/recent?limit=10")
        self.assertEqual(op.requests[0].get_method(), "GET")
        self.assertIsNone(op.requests[0].data)

    def test_forget(self) -> None:
        mid = "6f1b2c34-0000-4000-8000-000000000001"
        c, op = make_client([(200, json_bytes({"forgotten": mid}))])
        self.assertEqual(c.forget(mid), mid)
        self.assertEqual(op.requests[0].full_url, f"{BASE}/forget?id={mid}")
        self.assertEqual(op.requests[0].get_method(), "DELETE")

    def test_list_rooms(self) -> None:
        c, op = make_client(
            [
                (
                    200,
                    json_bytes(
                        {
                            "rooms": [
                                {
                                    "room_id": "r1",
                                    "namespace": "default",
                                    "title": "Room One",
                                    "created_at": "2025-01-01T00:00:00Z",
                                }
                            ],
                            "total": 1,
                            "has_more": False,
                        }
                    ),
                )
            ]
        )
        rooms, meta = c.list_rooms()
        self.assertIsInstance(rooms[0], Room)
        self.assertEqual(rooms[0].room_id, "r1")
        self.assertEqual(meta, {"total": 1, "has_more": False})
        self.assertEqual(op.requests[0].full_url, f"{BASE}/room/list")

    def test_create_room_201(self) -> None:
        c, op = make_client([(201, json_bytes({"id": "r1", "slug": "room-one"}))])
        r = c.create_room("r1", title="Room One")
        self.assertEqual(r["id"], "r1")
        self.assertEqual(op.requests[0].full_url, f"{BASE}/room/create")
        self.assertEqual(
            json.loads(op.requests[0].data.decode()),
            {"room_id": "r1", "title": "Room One"},
        )

    def test_room_remember(self) -> None:
        c, op = make_client([(200, json_bytes(MEMORY))])
        m = c.room_remember({"room_id": "r1", "content": "hello"})
        self.assertEqual(m.id, MEMORY["id"])
        self.assertEqual(op.requests[0].full_url, f"{BASE}/room/remember")
        self.assertEqual(json.loads(op.requests[0].data.decode())["room_id"], "r1")

    def test_room_recall(self) -> None:
        c, op = make_client([(200, json_bytes({"results": [MEMORY]}))])
        r = c.room_recall({"room_id": "r1", "query": "hello"})
        self.assertEqual(len(r.results), 1)
        self.assertEqual(op.requests[0].full_url, f"{BASE}/room/recall")


class TestErrors(unittest.TestCase):
    def test_4xx_json_body(self) -> None:
        c, _ = make_client(
            [(400, json_bytes({"error": "invalid_request", "message": "query is empty"}))]
        )
        with self.assertRaises(UtekeError) as cm:
            c.recall({"query": ""})
        self.assertEqual(cm.exception.code, "invalid_request")
        self.assertEqual(cm.exception.message, "query is empty")
        self.assertEqual(cm.exception.status, 400)

    def test_non_json_error_body(self) -> None:
        c, _ = make_client([(502, b"Bad Gateway")])
        with self.assertRaises(UtekeError) as cm:
            c.recent()
        self.assertEqual(cm.exception.status, 502)
        self.assertIn("Bad Gateway", cm.exception.message)
        self.assertEqual(cm.exception.code, "http_error")

    def test_workspace_required(self) -> None:
        c, _ = make_client(
            [
                (
                    400,
                    json_bytes(
                        {
                            "error": "workspace_required",
                            "message": "key has multiple workspaces — pass ?workspace=<id>",
                            "workspaces": ["w1", "w2"],
                        }
                    ),
                )
            ]
        )
        with self.assertRaises(UtekeError) as cm:
            c.remember({"content": "x"})
        self.assertEqual(cm.exception.code, "workspace_required")
        self.assertEqual(cm.exception.status, 400)

    def test_workspace_param_appended(self) -> None:
        c, op = make_client([(200, json_bytes([MEMORY]))], workspace="w1")
        c.recent()
        self.assertEqual(op.requests[0].full_url, f"{BASE}/recent?workspace=w1")


class TestPatchedUrlopen(unittest.TestCase):
    """Same coverage via patching urllib.request.urlopen (default opener path)."""

    def test_error_via_patched_urlopen(self) -> None:
        c = UtekeClient(BASE, "sk-test")
        err = urllib.error.HTTPError(
            f"{BASE}/recent",
            403,
            "Forbidden",
            {},
            io.BytesIO(json_bytes({"error": "forbidden", "message": "read-only key"})),  # type: ignore[arg-type]
        )
        with mock.patch("urllib.request.urlopen", side_effect=err):
            with self.assertRaises(UtekeError) as cm:
                c.recent()
        self.assertEqual(cm.exception.code, "forbidden")
        self.assertEqual(cm.exception.status, 403)

    def test_workspace_required_via_patched_urlopen(self) -> None:
        c = UtekeClient(BASE, "sk-test")
        err = urllib.error.HTTPError(
            f"{BASE}/remember",
            400,
            "Bad Request",
            {},
            io.BytesIO(
                json_bytes({"error": "workspace_required", "message": "pass ?workspace=<id>"})
            ),  # type: ignore[arg-type]
        )
        with mock.patch("urllib.request.urlopen", side_effect=err):
            with self.assertRaises(UtekeError) as cm:
                c.remember({"content": "x"})
        self.assertEqual(cm.exception.code, "workspace_required")


if __name__ == "__main__":
    unittest.main()
