from __future__ import annotations

from typing import Any

from .models import Dependant

multipart_not_installed_error = (
    'Form data requires "python-multipart" to be installed. \n'
    'You can install "python-multipart" with: \n\n'
    "pip install python-multipart\n"
)
multipart_incorrect_install_error = (
    'Form data requires "python-multipart" to be installed. '
    'It seems you installed "multipart" instead. \n'
    'You can remove "multipart" with: \n\n'
    "pip uninstall multipart\n\n"
    'And then install "python-multipart" with: \n\n'
    "pip install python-multipart\n"
)


def ensure_multipart_is_installed() -> None:
    return None


def get_parameterless_sub_dependant(*, depends: Any, path: str) -> Dependant:
    return Dependant(
        call=getattr(depends, "dependency", None),
        path=path,
        scope=getattr(depends, "scope", None),
        own_oauth_scopes=list(getattr(depends, "scopes", []) or []),
    )


def get_flat_dependant(
    dependant: Dependant,
    *,
    skip_repeats: bool = False,
    visited: list[Any] | None = None,
    parent_oauth_scopes: list[str] | None = None,
) -> Dependant:
    return dependant


def _should_embed_body_fields(*args: Any, **kwargs: Any) -> bool:
    return False


def get_body_field(*args: Any, **kwargs: Any) -> Any:
    return None


def get_dependant(
    *args: Any,
    path: str = "",
    call: Any = None,
    scope: str | None = None,
    own_oauth_scopes: list[str] | None = None,
    **kwargs: Any,
) -> Dependant:
    return Dependant(path=path, call=call, scope=scope, own_oauth_scopes=own_oauth_scopes or [])


def get_stream_item_type(*args: Any, **kwargs: Any) -> Any:
    return None


def get_typed_return_annotation(annotation: Any) -> Any:
    return annotation


def get_typed_annotation(
    annotation: Any, globalns: dict[str, Any] | None = None, localns: dict[str, Any] | None = None
) -> Any:
    return annotation


def solve_dependencies(*args: Any, **kwargs: Any) -> tuple[dict[str, Any], list[Any], Any, Any]:
    return {}, [], None, None
