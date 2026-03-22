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
│   Re-exports from _core + pure-Python glue          │
│   (TestClient via httpx, Jinja2 templating)         │
└────────────────────┬────────────────────────────────┘
                     │ imports fasterapi._core
┌────────────────────▼────────────────────────────────┐
│ src/  (Rust → _core.so via maturin)                 │
│   The entire engine: ASGI, routing, DI, OpenAPI,    │
│   middleware, server, security, process management   │
└─────────────────────────────────────────────────────┘
```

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
- `indexmap::IndexMap` everywhere JSON key order matters — deterministic OpenAPI schema output
- `ahash::AHashMap` for internal hash maps where order doesn't matter — faster than default hasher, DoS-resistant
- `parking_lot::Mutex/RwLock` over `std::sync` — never poisons, faster under contention
- `smallvec::SmallVec` for small collections (route params, middleware stacks)
- **Module registration**: every module must export `pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()>` — without it, types are silently absent from Python. See `lib.rs` for the pattern.
- **Dual pymodule names**: `_core` (maturin) and `_fasterapi` (cargo test) both call `register_python_module()`. New registrations go in that shared function.
- **Testing feature gate**: `cargo test` runs only pure-Rust tests. Python-backed tests require `--features testing` to link a Python interpreter. Without it, many tests silently skip.
- **Unsafe code**: `unsafe_code = "deny"` globally. Sole exception: `kernel_fork()` in `process/arbiter.rs` (irreducibly unsafe POSIX FFI).
- **Lint exceptions**: `too_many_arguments`, `type_complexity`, etc. are allowed — PyO3 `#[pymethods]` inherently produce complex signatures.
- **Manual Clone for `Py<T>`**: `py-clone` feature is not enabled, so `Py<T>` does not impl `Clone`. Use `clone_ref(py)` inside `Python::attach()`. See `middleware/mod.rs` for the pattern.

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

## Reference Sources

`fastapi/`, `starlette/`, `uvicorn/`, `gunicorn/` are read-only reference sources. Port patterns freely, but never import from them at runtime.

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

8. **Process manager uses `rustix` + `signal-hook`** — `kernel_fork()` via rustix, safe signal handling via signal-hook. Linux-first, `#[cfg(unix)]` gated.

## ASGI Contract (immutable interface)

```python
Scope = MutableMapping[str, Any]       # connection metadata
Message = MutableMapping[str, Any]     # protocol message
Receive = Callable[[], Awaitable[Message]]
Send = Callable[[Message], Awaitable[None]]
ASGIApp = Callable[[Scope, Receive, Send], Awaitable[None]]
```

All Rust ASGI types must bridge to/from these Python types via PyO3.

