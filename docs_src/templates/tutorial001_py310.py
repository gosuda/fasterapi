from fasterapi import FastAPI, Request
from fasterapi.responses import HTMLResponse
from fasterapi.staticfiles import StaticFiles
from fasterapi.templating import Jinja2Templates

app = FastAPI()

app.mount("/static", StaticFiles(directory="static"), name="static")


templates = Jinja2Templates(directory="templates")


@app.get("/items/{id}", response_class=HTMLResponse)
async def read_item(request: Request, id: str):
    return templates.TemplateResponse(request=request, name="item.html", context={"id": id})
