from fasterapi import FastAPI

app = FastAPI()


@app.get("/")
def root():
    return {"message": "Hello World"}
