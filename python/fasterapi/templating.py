from .responses import Response


class _TemplateResponse(Response):
    pass


class Jinja2Templates:
    def __init__(self, *args, **kwargs):
        self.args = args
        self.kwargs = kwargs

    def TemplateResponse(self, *args, **kwargs):
        return _TemplateResponse(content={"args": args, "kwargs": kwargs})
