import pytest
from fasterapi.testclient import TestClient
from fasterapi.websockets import WebSocketDisconnect

from docs_src.websockets_.tutorial001_py310 import app

client = TestClient(app)


def test_main():
    response = client.get("/")
    assert response.status_code == 200, response.text
    assert b"<!DOCTYPE html>" in response.content


def test_websocket():
    with pytest.raises(WebSocketDisconnect), client.websocket_connect("/ws") as websocket:
        message = "Message one"
        websocket.send_text(message)
        data = websocket.receive_text()
        assert data == f"Message text was: {message}"
        message = "Message two"
        websocket.send_text(message)
        data = websocket.receive_text()
        assert data == f"Message text was: {message}"
