from __future__ import annotations

from fasterapi.openapi.models import SecurityBase as SecurityBaseModel


class SecurityBase:
    model: SecurityBaseModel
    scheme_name: str


__all__ = ["SecurityBase"]
