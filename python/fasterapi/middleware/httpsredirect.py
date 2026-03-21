class HTTPSRedirectMiddleware:
    def __init__(self, app=None, *args, **kwargs):
        self.app = app
        self.args = args
        self.kwargs = kwargs
