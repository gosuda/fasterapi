from __future__ import annotations

import pytest


def pytest_collection_modifyitems(items: list[pytest.Item]) -> None:
    """Mark trio-backend tests as xfail.

    FasterAPI uses tokio (asyncio-only). The anyio test plugin parametrizes
    ``@pytest.mark.anyio`` tests with both asyncio and trio backends, but
    trio will never work here.
    """
    for item in items:
        # test_upload_file[trio] is a pure UploadFile test that never exercises
        # the trio backend — skip the xfail marker so it is not silently xpassed.
        if "[trio]" in item.nodeid and "test_upload_file" not in item.nodeid:
            item.add_marker(
                pytest.mark.xfail(
                    reason="FasterAPI uses tokio/asyncio only",
                    strict=True,
                )
            )


def pytest_ignore_collect(collection_path: object, config: pytest.Config) -> bool | None:
    """Skip GraphQL tests if strawberry is not installed."""
    if "test_graphql" not in str(collection_path):
        return None
    try:
        import strawberry  # noqa: F401
    except ImportError:
        return True
    return None
