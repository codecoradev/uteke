"""uteke-sdk — thin zero-dependency REST client for the Uteke Cloud API.

MCP stays the primary interface; this SDK is the convenience layer for
plain-HTTP callers. Endpoints mirror the cloud server routes
(crates/server/src/http_memory.rs, http_rooms_docs.rs):

    POST   /remember               -> memory object
    POST   /recall                 -> {"results": [...], "next_cursor"?}
    POST   /search                 -> {"results": [...]}
    GET    /recent                 -> memory[]
    DELETE /forget?id=<uuid>       -> {"forgotten": "<id>"}
    POST   /room/create            -> 201 {"id", "slug"}
    GET    /room/list              -> {"rooms": [...]}
    POST   /room/remember          -> memory object
    POST   /room/recall            -> {"results": [...]}
    DELETE /room/delete?room_id=   -> {"deleted", "room_id", "unlinked_memories"}

Auth: ``Authorization: Bearer <api-key-or-token>`` on every call.
Errors: ``{"error": "<code>", "message": "..."}`` (cloud error_body shape)
with HTTP 4xx/5xx -> raised as :class:`UtekeError`.
"""

from __future__ import annotations

import json
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from typing import Any, Mapping

__all__ = ["UtekeClient", "UtekeError", "Memory", "Room", "RecallResult"]
__version__ = "0.1.0"


class UtekeError(Exception):
    """Typed error parsed from the server's error JSON body."""

    def __init__(self, code: str, message: str, status: int, body: Any = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.status = status
        self.body = body


@dataclass
class Memory:
    """A memory as returned by the server (mem_json shape)."""

    id: str
    namespace: str
    content: str
    tags: list[str] = field(default_factory=list)
    metadata: dict[str, Any] = field(default_factory=dict)
    memory_type: str = "fact"
    importance: float = 0.0
    pinned: bool = False
    content_type: str = "text"
    slug: str | None = None
    created_at: str | None = None
    updated_at: str | None = None
    deprecated: bool = False
    author: str | None = None
    extra: dict[str, Any] = field(default_factory=dict)

    @classmethod
    def from_json(cls, raw: Mapping[str, Any]) -> Memory:
        known = {
            f for f in cls.__dataclass_fields__  # type: ignore[attr-defined]
            if f != "extra"
        }
        return cls(
            **{k: v for k, v in raw.items() if k in known},  # type: ignore[arg-type]
            extra={k: v for k, v in raw.items() if k not in known},
        )


@dataclass
class Room:
    """A room summary as returned by GET /room/list."""

    room_id: str
    namespace: str = "default"
    title: str | None = None
    created_at: str | None = None
    memory_count: int | None = None
    extra: dict[str, Any] = field(default_factory=dict)

    @classmethod
    def from_json(cls, raw: Mapping[str, Any]) -> Room:
        known = set(cls.__dataclass_fields__) - {"extra"}  # type: ignore[attr-defined]
        return cls(
            **{k: v for k, v in raw.items() if k in known},  # type: ignore[arg-type]
            extra={k: v for k, v in raw.items() if k not in known},
        )


@dataclass
class RecallResult:
    """POST /recall response: ranked results plus an optional cursor."""

    results: list[dict[str, Any]] = field(default_factory=list)
    next_cursor: str | None = None


class UtekeClient:
    """Thin REST client over the documented Uteke Cloud API.

    Args:
        base_url: server base URL, e.g. ``https://api.uteke.cloud``.
        api_key: bearer token / API key.
        workspace: optional workspace id (multi-workspace keys); appended
            as ``?workspace=<id>`` on every call.
        opener: injectable urllib opener for tests; defaults to
            ``urllib.request.build_opener()``.
    """

    def __init__(
        self,
        base_url: str,
        api_key: str,
        *,
        workspace: str | None = None,
        opener: urllib.request.OpenerDirector | None = None,
    ) -> None:
        if not base_url:
            raise ValueError("base_url is required")
        if not api_key:
            raise ValueError("api_key is required")
        self._base_url = base_url.rstrip("/")
        self._api_key = api_key
        self._workspace = workspace
        self._opener = opener

    def _open(self, req: urllib.request.Request):
        if self._opener is not None:
            return self._opener.open(req)
        return urllib.request.urlopen(req)

    # ── public API ──────────────────────────────────────────────────

    def remember(self, input: Mapping[str, Any]) -> Memory:
        """POST /remember -> memory object."""
        return Memory.from_json(self._request_json("POST", "/remember", body=dict(input)))

    def recall(self, input: Mapping[str, Any]) -> RecallResult:
        """POST /recall -> results + optional next_cursor."""
        raw = self._request_json("POST", "/recall", body=dict(input))
        return RecallResult(
            results=list(raw.get("results", [])),
            next_cursor=raw.get("next_cursor"),
        )

    def search(self, input: Mapping[str, Any]) -> list[Memory]:
        """POST /search — keyword search."""
        raw = self._request_json("POST", "/search", body=dict(input))
        return [Memory.from_json(r) for r in raw.get("results", [])]

    def recent(self, **options: Any) -> list[Memory]:
        """GET /recent — list recent memories."""
        raw = self._request_json("GET", "/recent", query=options)
        return [Memory.from_json(r) for r in raw]

    def forget(self, id: str) -> str:
        """DELETE /forget?id=<uuid> -> the resolved forgotten id."""
        raw = self._request_json("DELETE", "/forget", query={"id": id})
        return str(raw["forgotten"])

    def list_rooms(
        self, *, limit: int | None = None, offset: int | None = None
    ) -> tuple[list[Room], dict[str, Any]]:
        """GET /room/list -> (rooms, page metadata such as total/has_more)."""
        query: dict[str, Any] = {}
        if limit is not None:
            query["limit"] = limit
        if offset is not None:
            query["offset"] = offset
        raw = self._request_json("GET", "/room/list", query=query)
        return [Room.from_json(r) for r in raw.get("rooms", [])], {
            k: v for k, v in raw.items() if k != "rooms"
        }

    def create_room(self, room_id: str, *, title: str | None = None) -> dict[str, Any]:
        """POST /room/create -> {"id", "slug"} (HTTP 201)."""
        body: dict[str, Any] = {"room_id": room_id}
        if title is not None:
            body["title"] = title
        return self._request_json("POST", "/room/create", body=body)

    def room_remember(self, input: Mapping[str, Any]) -> Memory:
        """POST /room/remember -> memory object."""
        return Memory.from_json(
            self._request_json("POST", "/room/remember", body=dict(input))
        )

    def room_recall(self, input: Mapping[str, Any]) -> RecallResult:
        """POST /room/recall -> results + optional next_cursor."""
        raw = self._request_json("POST", "/room/recall", body=dict(input))
        return RecallResult(
            results=list(raw.get("results", [])),
            next_cursor=raw.get("next_cursor"),
        )

    def delete_room(self, room_id: str) -> dict[str, Any]:
        """DELETE /room/delete?room_id=<id> -> deletion report."""
        return self._request_json(
            "DELETE", "/room/delete", query={"room_id": room_id}
        )

    # ── internals ───────────────────────────────────────────────────

    def _request_json(
        self,
        method: str,
        path: str,
        *,
        body: Mapping[str, Any] | None = None,
        query: Mapping[str, Any] | None = None,
    ) -> Any:
        url = self._base_url + path
        params = {**(query or {})}
        if self._workspace:
            params["workspace"] = self._workspace
        pairs = [
            f"{k}={urllib.request.quote(str(v), safe='')}"
            for k, v in params.items()
            if v is not None
        ]
        if pairs:
            url += "?" + "&".join(pairs)

        data = None
        headers = {
            "Authorization": f"Bearer {self._api_key}",
            "Accept": "application/json",
        }
        if body is not None:
            data = json.dumps(body).encode("utf-8")
            headers["Content-Type"] = "application/json"

        req = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with self._open(req) as resp:  # noqa: S310
                text = resp.read().decode("utf-8")
                status = resp.status
        except urllib.error.HTTPError as e:
            text = e.read().decode("utf-8", errors="replace")
            raise self._parse_error(text, e.code) from None

        if not text:
            return None
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            raise UtekeError(
                "invalid_response",
                f"non-JSON success response: {text[:200]}",
                status,
                text,
            ) from None

    @staticmethod
    def _parse_error(text: str, status: int) -> UtekeError:
        try:
            parsed = json.loads(text)
            if isinstance(parsed, dict) and isinstance(parsed.get("error"), str):
                return UtekeError(
                    code=parsed.get("code", parsed["error"]),
                    message=parsed.get("message", "request failed"),
                    status=status,
                    body=parsed,
                )
        except (json.JSONDecodeError, ValueError):
            pass
        return UtekeError(
            "http_error", text[:500] or f"HTTP {status}", status, text
        )
