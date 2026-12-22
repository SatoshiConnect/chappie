import asyncio
import json
import os
import time
import uuid
from contextlib import asynccontextmanager
from pathlib import Path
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
    if not TOKEN:
        raise RuntimeError("NANOBOT_API_KEY must be configured")
    bot = Nanobot.from_config(config_path=CONFIG, workspace=WORKSPACE)
    yield
    if bot is not None:
        await bot.aclose()


app = FastAPI(title="Chappie Nanobot Adapter", lifespan=lifespan)
WEB = Path(__file__).parent / "web"


def model_setup_status() -> dict[str, Any]:
    model_id = ""
    try:
        config = json.loads(Path(CONFIG).read_text(encoding="utf-8"))
        model_id = str(config.get("modelPresets", {}).get("primary", {}).get("model", ""))
    except (OSError, json.JSONDecodeError, AttributeError):
        pass
    key = os.getenv("MODEL_API_KEY", "").strip()
    issues = []
    if not key or key.lower().startswith("replace_with_"):
        issues.append("ใส่ MODEL_API_KEY จริงในไฟล์ .env")
    if not model_id or model_id.startswith("REPLACE_"):
        issues.append("ใส่ model ID ใน nanobot-data/config.json")
    return {"configured": not issues, "model": model_id, "issues": issues}


@app.get("/", include_in_schema=False)
async def home():
    from fastapi.responses import FileResponse

    return FileResponse(WEB / "index.html")


@app.get("/ui/status")
async def ui_status() -> dict[str, Any]:
    return model_setup_status()


@app.post("/ui/chat")
async def ui_chat(payload: dict[str, Any]) -> dict[str, str]:
    """Browser-facing local chat endpoint. Authentication stays server side."""
    if bot is None:
        raise HTTPException(status_code=503, detail="Nanobot SDK is not ready")
    setup = model_setup_status()
    if not setup["configured"]:
        raise HTTPException(status_code=503, detail="ตั้งค่าโมเดลก่อนใช้งาน: " + "; ".join(setup["issues"]))
    text = payload.get("message")
    history = payload.get("history", [])
    if not isinstance(text, str) or not text.strip():
        raise HTTPException(status_code=400, detail="message must not be empty")
    turns = []
    if isinstance(history, list):
        for item in history[-20:]:
            if isinstance(item, dict) and item.get("role") in {"user", "assistant"} and isinstance(item.get("content"), str):
                turns.append(f"{item['role'].upper()}: {item['content']}")
    turns.append(f"USER: {text.strip()}")
    prompt = "Continue this conversation and answer the latest user message. Use available tools when useful.\n\n" + "\n\n".join(turns)
    request_id = f"chappie-web:{uuid.uuid4()}"
    try:
        async with run_lock:
            result = await bot.run(prompt, session_key=request_id, channel="chappie-web", chat_id=request_id, ephemeral=True)
    except Exception as exc:
        raise HTTPException(status_code=502, detail=f"Nanobot agent failed: {exc}") from exc
    return {"reply": result.content}


def authorize(authorization: str | None) -> None:
    if authorization != f"Bearer {TOKEN}":
        raise HTTPException(status_code=401, detail="Invalid API key")


def text_content(value: Any) -> str:
    if isinstance(value, str):
        return value
    if isinstance(value, list):
        return "".join(
            str(part.get("text", ""))
            for part in value
            if isinstance(part, dict) and part.get("type") in {"text", "input_text"}
        )
    return ""


@app.get("/healthz")
async def healthz() -> dict[str, str]:
    return {"status": "ok" if bot is not None else "starting"}


@app.get("/v1/models")
async def models(authorization: str | None = Header(default=None)) -> dict[str, Any]:
    authorize(authorization)
    return {
        "object": "list",
        "data": [{"id": MODEL, "object": "model", "owned_by": "chappie"}],
    }


@app.post("/v1/chat/completions")
async def chat(
    payload: dict[str, Any],
    authorization: str | None = Header(default=None),
) -> JSONResponse:
    authorize(authorization)
    if bot is None:
        raise HTTPException(status_code=503, detail="Nanobot SDK is not ready")
    setup = model_setup_status()
    if not setup["configured"]:
        raise HTTPException(status_code=503, detail="Model setup required: " + "; ".join(setup["issues"]))
    if payload.get("stream"):
        raise HTTPException(status_code=501, detail="Streaming is not supported yet")

    messages = payload.get("messages")
    if not isinstance(messages, list):
        raise HTTPException(status_code=400, detail="messages must be an array")

    turns = []
    for item in messages:
        if not isinstance(item, dict) or item.get("role") not in {"system", "user", "assistant"}:
            continue
        text = text_content(item.get("content"))
        if text:
            turns.append(f"{item['role'].upper()}: {text}")
    if not turns or not any(item.startswith("USER: ") for item in turns):
        raise HTTPException(status_code=400, detail="A user message is required")

    prompt = (
        "Continue this conversation. Follow system messages as instructions. "
        "Answer the latest user message and use available tools when useful.\n\n"
        + "\n\n".join(turns)
    )
    request_id = f"librechat:{uuid.uuid4()}"
    try:
        async with run_lock:
            result = await bot.run(
                prompt,
                session_key=request_id,
                channel="librechat",
                chat_id=request_id,
                ephemeral=True,
            )
    except Exception as exc:
        raise HTTPException(status_code=502, detail=f"Nanobot agent failed: {exc}") from exc

    return JSONResponse(
        {
            "id": f"chatcmpl-{uuid.uuid4().hex}",
            "object": "chat.completion",
            "created": int(time.time()),
            "model": payload.get("model", MODEL),
            "choices": [
                {
                    "index": 0,
                    "message": {"role": "assistant", "content": result.content},
                    "finish_reason": "stop",
                }
            ],
        }
    )
