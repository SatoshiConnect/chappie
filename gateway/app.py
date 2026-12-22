import asyncio
import os
from contextlib import asynccontextmanager
from typing import Any

from fastapi import FastAPI, Header, HTTPException
from fastapi.responses import JSONResponse
from nanobot import Nanobot

TOKEN = os.getenv("NANOBOT_API_KEY", "")
MODEL = os.getenv("NANOBOT_MODEL", "nanobot")
CONFIG = os.getenv("NANOBOT_CONFIG", "/data/config.json")
WORKSPACE = os.getenv("NANOBOT_WORKSPACE", "/data/workspace")
bot: Nanobot | None = None
run_lock = asyncio.Lock()


@asynccontextmanager
async def lifespan(_: FastAPI):
    global bot
    bot = Nanobot.from_config(config_path=CONFIG, workspace=WORKSPACE)
    yield
    if bot is not None:
        await bot.aclose()


app = FastAPI(title="Chappie Nanobot Adapter", lifespan=lifespan)


def authorize(authorization: str | None) -> None:
    if TOKEN and authorization != f"Bearer {TOKEN}":
        raise HTTPException(status_code=401, detail="Invalid API key")


@app.get("/v1/models")
async def models(authorization: str | None = Header(default=None)) -> dict[str, Any]:
    authorize(authorization)
    return {"object": "list", "data": [{"id": MODEL, "object": "model", "owned_by": "nanobot"}]}


@app.post("/v1/chat/completions")
async def chat(payload: dict[str, Any], authorization: str | None = Header(default=None)) -> JSONResponse:
    authorize(authorization)
    if bot is None:
        raise HTTPException(status_code=503, detail="Nanobot SDK is not ready")
    if payload.get("stream"):
        raise HTTPException(status_code=501, detail="Streaming is not implemented by this adapter yet")
    messages = payload.get("messages", [])
    user_text = "\\n".join(str(item.get("content", "")) for item in messages if item.get("role") == "user")
    if not user_text:
        raise HTTPException(status_code=400, detail="A user message is required")
    conversation = str(payload.get("conversation_id") or payload.get("user") or "default")
    try:
        async with run_lock:
            result = await bot.run(user_text, session_key=f"librechat:{conversation}", channel="librechat", chat_id=conversation)
    except Exception as exc:
        raise HTTPException(status_code=502, detail=f"Nanobot agent failed: {exc}") from exc
    return JSONResponse({"id": "chappie-response", "object": "chat.completion", "created": 0,
                         "model": payload.get("model", MODEL), "choices": [{"index": 0,
                         "message": {"role": "assistant", "content": result.content}, "finish_reason": "stop"}]})
