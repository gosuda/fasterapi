from __future__ import annotations

try:
    from fasterapi.cli import main
except ImportError:
    try:
        from fastapi.cli import main  # type: ignore[no-redef]
    except ImportError:

        def main() -> None:  # type: ignore[misc]
            import sys

            print(
                "fasterapi-cli is not installed. Install it with: pip install fasterapi-cli",
                file=sys.stderr,
            )
            sys.exit(1)


main()
