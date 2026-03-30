# Redirect `python -m fastapi` to the fastapi-cli package.
# The local fastapi/ directory shadows the pip-installed fastapi package,
# so this file ensures `python -m fastapi dev ...` still works by forwarding
# to the installed fastapi-cli.
from fastapi_cli.cli import main as _main

_main()
