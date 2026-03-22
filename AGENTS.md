# FasterAPI — Agent Reference

@fastapi/

## Project

FasterAPI is a full Rust port of FastAPI + Starlette + Uvicorn + Gunicorn, exposed to Python via PyO3.
**Rust-first**: the core engine lives in `src/` as a Rust crate compiled to a Python extension module (`fasterapi._core`).
A thin Python facade in `python/fasterapi/` re-exports Rust types and adds pure-Python glue (TestClient, Jinja2 templates).

**No runtime dependency** on `fastapi`, `starlette`, `uvicorn`, or `gunicorn`. Those directories are read-only references.

## Architecture

```
┌─────────────────────────────────────────────────────┐
│ python/fasterapi/                                   │
│   __init__.py   ── re-exports from _core            │
│   testclient.py ── httpx.ASGITransport (pure Python)│
│   templating.py ── Jinja2 (pure Python)             │
└────────────────────┬────────────────────────────────┘
                     │ imports fasterapi._core
┌────────────────────▼────────────────────────────────┐
│ src/  (Rust → _core.so via maturin)                 │
│   lib.rs            #[pymodule] _core               │
│   asgi/             ASGI types, Request, Response    │
│   app/              FasterAPI, APIRouter             │
│   params/           Path, Query, Body, Depends, etc. │
│   di/               Dependency injection engine      │
│   openapi/          OpenAPI 3.1.0 schema generation  │
│   security/         HTTPBearer, OAuth2, APIKey, etc. │
│   middleware/       CORS, GZip, error handlers       │
│   server/           Hyper+Tokio HTTP server          │
│   process/          Fork-based process manager       │
│   exceptions.rs     HTTPException, ValidationError   │
│   encoders.rs       jsonable_encoder (serde bridge)  │
│   status.rs         HTTP status code constants       │
│   background.rs     BackgroundTasks                  │
│   datastructures.rs UploadFile, State, URL           │
└─────────────────────────────────────────────────────┘
```

## Toolchain

| Tool       | Version  | Usage                                |
|------------|----------|--------------------------------------|
| Rust       | 1.94.0   | Edition 2024, stable                 |
| Python     | 3.13     | Runtime target (>=3.10 supported)    |
| maturin    | 1.12.6   | Build system (Cargo.toml + pyproject.toml) |
| uv         | 0.10.12  | Python package/venv management       |
| ruff       | 0.15.6   | Python linter + formatter            |
| pyright    | 1.1.408  | Python type checker                  |
| pytest     | 9.x      | Python test runner                   |
| cargo test |          | Rust test runner                     |

## Build Commands

```bash
# Rust check
cargo check && cargo clippy -- -D warnings

# Build Python extension
PATH=".venv/bin:$PATH" maturin develop

# Release build
PATH=".venv/bin:$PATH" maturin develop --release

# Python tests
PATH=".venv/bin:$PATH" pytest tests/ --tb=short -q

# Rust tests
cargo test

# Lint Python
PATH=".venv/bin:$PATH" ruff check python/

# Type check Python
PATH=".venv/bin:$PATH" pyright python/fasterapi/
```

## Conventions

### Rust
- Edition 2024, `#[warn(clippy::pedantic)]`, `#[deny(clippy::correctness)]`
- `thiserror` for library errors, `anyhow` for application errors
- `#[pyclass]` for all Python-visible types
- `#[pymethods]` for Python-visible methods
- Async functions use `pyo3-async-runtimes::tokio::future_into_py()`
- Naming: Rust snake_case internally, Python-compatible names in `#[pyclass(name = "...")]`
- `compact_str::CompactString` for short strings, `String` otherwise
- `indexmap::IndexMap` everywhere JSON key order matters (OpenAPI schemas)
- `ahash::AHashMap` for internal hash maps where order doesn't matter
- `parking_lot::Mutex/RwLock` over `std::sync`
- `smallvec::SmallVec` for small collections (route params, middleware stacks)

### Python facade
- Minimal: only re-exports from `fasterapi._core` and pure-Python glue
- NO imports from `fastapi`, `starlette`, `uvicorn`, or `gunicorn`
- `from __future__ import annotations` in every file
- Type hints on all public API

### Testing
- Python tests in `tests/` (581 files, ported from FastAPI test suite)
- Rust tests in `src/` modules (`#[cfg(test)] mod tests`)
- Both must pass: `cargo test && pytest tests/`
- Use `inline_snapshot` for OpenAPI schema assertions in Python

### Commits
- Conventional: `feat|fix|refactor|test|chore(scope): description`
- Atomic: one logical change per commit

## Reference Sources (read-only)

| Directory    | What                         | LOC    |
|-------------|------------------------------|--------|
| `fastapi/`  | FastAPI v0.135.1 source      | 19,292 |
| `starlette/`| Starlette v1.0.0rc1 source   | 6,584  |
| `uvicorn/`  | Uvicorn source               | 6,120  |
| `gunicorn/` | Gunicorn source              | 22,411 |

Read these freely. Copy patterns, port logic. But never `import` from them at runtime.

## Key Design Decisions

1. **No Python class inheritance from Starlette** — `#[pyclass]` cannot subclass Python classes.
   FasterAPI implements `__call__(scope, receive, send)` directly as ASGI3.

2. **Routing uses `matchit` crate** — zero-copy radix trie, replaces Starlette's regex router.
   Path params: `/{name}` syntax (matchit native), converted from `{name}` (Starlette) at registration.

3. **Pydantic called via PyO3** — validation stays in Pydantic (no reimplementation).
   Rust extracts raw values from scope/body, passes to `TypeAdapter.validate_python()`.

4. **Async bridge** — `pyo3-async-runtimes::tokio::future_into_py()` for Rust→Python coroutines.
   Python `async def` handlers called via `pyo3_async_runtimes::tokio::into_future()`.

5. **TestClient stays Python** — `httpx.ASGITransport` + `anyio`. No Rust needed.

6. **JSON via serde_json** — Rust serialization for responses. `jsonable_encoder` bridges
   Python objects → serde_json::Value via PyO3 extraction.

7. **HTTP server uses Hyper 1.x** — `hyper::server::conn::http1::Builder` + Tokio TCP listener.
   WebSocket upgrade via `tokio-tungstenite`.

8. **Process manager uses `nix` crate** — `fork()`, signals, heartbeat. Linux-first.

## ASGI Contract (immutable interface)

```python
Scope = MutableMapping[str, Any]       # connection metadata
Message = MutableMapping[str, Any]     # protocol message  
Receive = Callable[[], Awaitable[Message]]
Send = Callable[[Message], Awaitable[None]]
ASGIApp = Callable[[Scope, Receive, Send], Awaitable[None]]
```

All Rust ASGI types must bridge to/from these Python types via PyO3.

## Crate Dependencies (key ones)

| Crate                  | Version | Purpose                        |
|------------------------|---------|--------------------------------|
| pyo3                   | 0.28.2  | Python bindings                |
| pyo3-async-runtimes    | 0.28.0  | Async bridge (tokio)           |
| tokio                  | 1.50    | Async runtime                  |
| hyper                  | 1.8     | HTTP server                    |
| matchit                | 0.9.1   | URL router (radix trie)        |
| serde_json             | 1.0.149 | JSON serialization             |
| indexmap                | 2.13    | Ordered maps (OpenAPI)         |
| multer                 | 3.1     | Multipart form parsing         |
| tokio-tungstenite      | 0.29    | WebSocket                      |
