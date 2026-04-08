from __future__ import annotations

import pytest


def pytest_collection_modifyitems(items: list[pytest.Item]) -> None:
    """Mark trio-backend tests as xfail.

    FasterAPI uses tokio (asyncio-only). The anyio test plugin parametrizes
    ``@pytest.mark.anyio`` tests with both asyncio and trio backends, but
    trio will never work here.
    """
    for item in items:
        if "[trio]" in item.nodeid:
            item.add_marker(
                pytest.mark.xfail(
                    reason="FasterAPI uses tokio/asyncio only",
                    strict=False,
                )
            )
