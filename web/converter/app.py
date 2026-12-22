"""LD Converter web API (FAZ 2). Tek isci + FIFO kuyruk, disk tabanli gecici alan.

Butun uclar /api/conv altindadir; nginx bu yolu 127.0.0.1:8011'e proxy'ler.
Govde her zaman diske akitilir (octet-stream ya da multipart), RAM'de tamponlanmaz.
"""
from __future__ import annotations

import asyncio
import os
import shutil
import time
import uuid
from contextlib import asynccontextmanager
from pathlib import Path

from fastapi import FastAPI, HTTPException, Request
from fastapi.responses import FileResponse
from starlette.datastructures import UploadFile

import engine

TMP = Path(os.environ.get("CONV_TMP", "/var/lib/conv_tmp"))
MAX_UPLOAD = 95 * 1024 * 1024
BATCH_MAX = 95 * 1024 * 1024
MAX_BATCH_FILES = 20
TTL = 600  # sn: biten isin dosyalari bu sure sonunda silinir
RATE_LIMIT = 20  # IP basina, pencerede
RATE_WINDOW = 3600
SWEEP_EVERY = 30

BATCH_OPS = {"pdf_merge": ("pdf", "birlestirilmis.pdf"), "archive_zip": ("zip", "arsiv.zip"), "archive_7z": ("7z", "arsiv.7z")}
# kaynak dosyayla cakisan cikti adlari: indirme adina ek
STEM_SUFFIX = {"pdf_split": "_sayfalar"}

QUEUE: asyncio.Queue[str] = asyncio.Queue()
JOBS: dict[str, dict] = {}
HITS: dict[str, list[float]] = {}
STARTED_AT = time.time()


# --------------------------------------------------------------------------- yardimci


def _new_job(name: str, target: str, size: int, kind: str = "single", op: str = "") -> dict:
    return {
        "id": uuid.uuid4().hex,
        "kind": kind,
        "op": op,
        "status": "queued",
        "source": name,
        "target": target,
        "input_size": size,
        "output_size": 0,
        "warnings": [],
        "created_at": time.time(),
        "finished_at": None,
        "error": None,
        "download": None,
    }


def _flag(value: str, name: str, default: bool) -> bool:
    if value == "" or value is None:
        return default
    low = value.strip().lower()
    if low in ("1", "true", "yes", "on"):
        return True
    if low in ("0", "false", "no", "off"):
        return False
    raise HTTPException(400, f"{name} boolean olmali (true/false)")


def _number(value: str, name: str, cast=float):
    if value == "" or value is None:
        return None
    try:
        parsed = cast(value)
    except ValueError:
        raise HTTPException(400, f"{name} sayisal olmali") from None
    if parsed < 0:
        raise HTTPException(400, f"{name} negatif olamaz")
    return parsed


def _options(params) -> dict:
    """Sorgu parametrelerini motora verilecek sozluge cevirir."""
    opts: dict = {}
    quality = _number(params.get("quality", ""), "quality", int)
    if quality is not None:
        if not 1 <= quality <= 100:
            raise HTTPException(400, "quality 1-100 arasinda olmali")
        opts["quality"] = quality
    dpi = _number(params.get("dpi", ""), "dpi", int)
    if dpi is not None:
        if not 50 <= dpi <= 600:
            raise HTTPException(400, "dpi 50-600 arasinda olmali")
        opts["dpi"] = dpi
    opts["strip_metadata"] = _flag(params.get("strip_metadata", ""), "strip_metadata", True)
    for key in ("trim_start", "trim_end"):
        value = _number(params.get(key, ""), key)
        if value is not None:
            opts[key] = value
    opts["mute"] = _flag(params.get("mute", ""), "mute", False)
    for key in ("pages", "password", "gif_preset"):
        value = (params.get(key) or "").strip()
        if value:
            opts[key] = value
    pdf_mode = (params.get("pdf_mode") or "").strip().lower()
    if pdf_mode:  # yalniz PDF -> DOCX icin anlamli, diger hedeflerde motor yok sayar
        if pdf_mode not in engine.PDF_MODES:
            raise HTTPException(400, "pdf_mode auto|math|layout olmali")
        opts["pdf_mode"] = pdf_mode
    return opts


def _purge(job_id: str) -> None:
    job = JOBS.pop(job_id, None)
    if job:
        job.pop("sources", None)
    shutil.rmtree(TMP / job_id, ignore_errors=True)


def _sweep_once(now: float | None = None) -> int:
    now = time.time() if now is None else now
    dropped = 0
    for job_id, job in list(JOBS.items()):
        finished = job["finished_at"] or 0
        if job["status"] in ("done", "failed") and now - finished > TTL:
            _purge(job_id)
            dropped += 1
    for ip, hits in list(HITS.items()):  # suresi dolmus rate-limit anahtarlari birikmesin
        alive = [stamp for stamp in hits if now - stamp < RATE_WINDOW]
        if alive:
            HITS[ip] = alive
        else:
            HITS.pop(ip, None)
    return dropped


# --------------------------------------------------------------------------- isci


async def _run_job(job: dict, workdir: Path) -> engine.Result:
    if job["kind"] == "batch":
        op = job["op"]
        sources = job.pop("sources")
        if op == "pdf_merge":
            out = workdir / "birlestirilmis.pdf"
            warnings = await asyncio.to_thread(engine.merge_pdfs, sources, out)
            return engine.Result(out, warnings)
        target = op.split("_", 1)[1]
        out = workdir / f"arsiv.{target}"
        warnings = await asyncio.to_thread(engine.make_archive, sources, out, target, job.pop("names", None))
        return engine.Result(out, warnings)
    src = workdir / f"in{Path(job['source']).suffix.lower()}"
    return await asyncio.to_thread(engine.convert, src, job["target"], workdir, job["opts"])


def _safe_stem(name: str) -> str:
    stem = "".join(c for c in Path(name).stem if c.isalnum() or c in "-_ .")
    return stem.strip(" .")[:60] or "dosya"


async def _work(job_id: str) -> None:
    job = JOBS.get(job_id)
    if not job or job["status"] != "queued":
        return
    job["status"] = "running"
    workdir = TMP / job_id
    try:
        result = await _run_job(job, workdir)
        # indirme adi/uzantisi gercek cikti dosyasindan: hedef etiketi degil dosya esas
        final = workdir / f"{_safe_stem(job['source'])}{STEM_SUFFIX.get(job['target'], '')}{engine.real_suffix(result.path)}"
        if job["kind"] == "batch":
            final = workdir / BATCH_OPS[job["op"]][1]
        if result.path != final:
            result.path.replace(final)
        job["download"] = final.name
        job["output_size"] = result.output_size or final.stat().st_size
        job["warnings"] = result.warnings
        job["status"] = "done"
    except engine.ConvertError as exc:
        job["status"] = "failed"
        job["error"] = str(exc)
    except Exception as exc:  # noqa: BLE001 - isci dongusu asla olmemeli
        job["status"] = "failed"
        job["error"] = f"beklenmeyen hata: {exc}"
    finally:
        for leftover in workdir.glob("in*"):
            leftover.unlink(missing_ok=True)
        job["finished_at"] = time.time()


async def _worker() -> None:
    while True:
        job_id = await QUEUE.get()
        try:
            await _work(job_id)
        finally:
            QUEUE.task_done()


async def _sweeper() -> None:
    while True:
        await asyncio.sleep(SWEEP_EVERY)
        _sweep_once()


@asynccontextmanager
async def lifespan(app: FastAPI):
    TMP.mkdir(parents=True, exist_ok=True)
    for stale in TMP.iterdir():  # onceki calismadan kalan artiklar
        if stale.is_dir():
            shutil.rmtree(stale, ignore_errors=True)
        else:
            stale.unlink(missing_ok=True)
    tasks = [asyncio.create_task(_worker()), asyncio.create_task(_sweeper())]
    try:
        yield
    finally:
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)


app = FastAPI(title="LD Converter API", version="2", lifespan=lifespan, docs_url=None, redoc_url=None)


def _client(request: Request) -> str:
    """Cloudflare -> nginx -> uygulama zinciri: yalniz guvenilir uctaki IP kullanilir."""
    headers = request.headers
    for name in ("cf-connecting-ip", "x-real-ip"):
        value = (headers.get(name) or "").strip()
        if value:
            return value
    forwarded = (headers.get("x-forwarded-for") or "").strip()
    if forwarded:
        # XFF'in ilk ogesi istemci uydurmasi olabilir; son oge nginx'in ekledigi gercek IP
        last = forwarded.split(",")[-1].strip()
        if last:
            return last
    return request.client.host if request.client else "?"


def _rate_ok(ip: str) -> bool:
    now = time.time()
    hits = [t for t in HITS.get(ip, []) if now - t < RATE_WINDOW]
    HITS[ip] = hits
    if len(hits) >= RATE_LIMIT:
        return False
    hits.append(now)
    return True


def _check_rate(request: Request) -> None:
    if not _rate_ok(_client(request)):
        raise HTTPException(429, f"saatte en fazla {RATE_LIMIT} donusum")


# --------------------------------------------------------------------------- uclar


@app.get("/api/conv/health")
async def health():
    return {
        "ok": True,
        "service": "ld-converter-api",
        "version": 2,
        "uptime": int(time.time() - STARTED_AT),
        "worker": "busy" if any(j["status"] == "running" for j in JOBS.values()) else "idle",
        "queued": QUEUE.qsize(),
        "jobs": len(JOBS),
        "limits": {
            "max_upload_mb": MAX_UPLOAD // (1024 * 1024),
            "batch_max_mb": BATCH_MAX // (1024 * 1024),
            "batch_files": MAX_BATCH_FILES,
            "ttl_s": TTL,
            "rate_per_hour": RATE_LIMIT,
        },
    }


@app.post("/api/conv/convert", status_code=202)
async def convert(request: Request, target: str, name: str = "dosya"):
    """Govde = dosyanin kendisi (octet-stream). `target` hedef, `name` orijinal ad."""
    _check_rate(request)
    target = target.strip().lower().lstrip(".")
    suffix = Path(name).suffix.lower()
    if not engine.supports(suffix, target):
        raise HTTPException(415, f"{suffix or 'uzantisiz'} -> {target} desteklenmiyor")
    opts = _options(request.query_params)

    job = _new_job(Path(name).name or f"dosya{suffix}", target, 0)
    job["opts"] = opts
    workdir = TMP / job["id"]
    workdir.mkdir(parents=True, exist_ok=True)
    size = await _drain(request.stream(), workdir / f"in{suffix}", MAX_UPLOAD, workdir)
    job["input_size"] = size
    JOBS[job["id"]] = job
    await QUEUE.put(job["id"])
    return {"id": job["id"], "status": job["status"], "queue": QUEUE.qsize()}


async def _drain(chunks, dest: Path, limit: int, workdir: Path) -> int:
    """Istek govdesini diske akitir; limit asilirsa temizleyip 413 firlatir."""
    size = 0
    with dest.open("wb") as sink:
        async for chunk in chunks:
            size += len(chunk)
            if size > limit:
                sink.close()
                shutil.rmtree(workdir, ignore_errors=True)
                raise HTTPException(413, f"dosya {limit // (1024 * 1024)} MB sinirini asti")
            sink.write(chunk)
    if size == 0:
        shutil.rmtree(workdir, ignore_errors=True)
        raise HTTPException(400, "bos govde")
    return size


@app.post("/api/conv/batch", status_code=202)
async def batch(request: Request, op: str):
    """Multipart `files`: pdf_merge icin PDF'ler, archive_* icin herhangi dosyalar."""
    _check_rate(request)
    op = op.strip().lower()
    if op not in BATCH_OPS:
        raise HTTPException(400, f"op {sorted(BATCH_OPS)} icinden biri olmali")
    expected, _ = BATCH_OPS[op]
    form = await request.form(max_files=MAX_BATCH_FILES, max_fields=4)
    uploads = [item for item in form.getlist("files") if isinstance(item, UploadFile)]
    if not uploads:
        raise HTTPException(400, "files alani bos")
    if len(uploads) > MAX_BATCH_FILES:
        raise HTTPException(413, f"en fazla {MAX_BATCH_FILES} dosya")
    for upload in uploads:
        if Path(upload.filename or "").suffix.lower() != f".{expected}" and op == "pdf_merge":
            raise HTTPException(415, f"pdf_merge yalniz PDF kabul eder: {upload.filename}")

    name = "birlestirilmis.pdf" if op == "pdf_merge" else f"arsiv.{expected}"
    job = _new_job(name, expected, 0, kind="batch", op=op)
    workdir = TMP / job["id"]
    workdir.mkdir(parents=True, exist_ok=True)
    sources: list[Path] = []
    total = 0
    try:
        for index, upload in enumerate(uploads):
            suffix = Path(upload.filename or f"dosya{index}").suffix.lower() or ".bin"
            dest = workdir / f"in{index:02d}{suffix}"
            total += await _drain(_upload_chunks(upload), dest, BATCH_MAX - total, workdir)
            if total > BATCH_MAX:
                raise HTTPException(413, f"toplam {BATCH_MAX // (1024 * 1024)} MB sinirini asti")
            sources.append(dest)
    except HTTPException:
        shutil.rmtree(workdir, ignore_errors=True)
        raise
    finally:
        for upload in uploads:
            await upload.close()

    job["input_size"] = total
    job["sources"] = sources
    job["names"] = [Path(upload.filename or f"dosya{i}").name for i, upload in enumerate(uploads)]
    JOBS[job["id"]] = job
    await QUEUE.put(job["id"])
    return {"id": job["id"], "status": job["status"], "files": len(sources), "queue": QUEUE.qsize()}


async def _upload_chunks(upload: UploadFile):
    while chunk := await upload.read(1024 * 1024):
        yield chunk


@app.get("/api/conv/jobs/{job_id}")
async def job_status(job_id: str):
    job = JOBS.get(job_id)
    if not job:
        raise HTTPException(404, "is bulunamadi (TTL gecmis olabilir)")
    payload = {
        key: job[key]
        for key in ("id", "kind", "op", "status", "source", "target", "input_size", "output_size", "warnings", "error")
    }
    payload["download"] = f"/api/conv/jobs/{job_id}/file" if job["status"] == "done" else None
    if job["input_size"] and job["output_size"]:
        payload["saved_percent"] = round((1 - job["output_size"] / job["input_size"]) * 100, 1)
    if job["finished_at"]:
        payload["expires_in"] = max(0, int(TTL - (time.time() - job["finished_at"])))
    return payload


@app.get("/api/conv/jobs/{job_id}/file")
async def job_file(job_id: str):
    job = JOBS.get(job_id)
    if not job:
        raise HTTPException(404, "is bulunamadi")
    if job["status"] != "done" or not job["download"]:
        raise HTTPException(409, f"is hazir degil: {job['status']}")
    path = TMP / job_id / job["download"]
    if not path.exists():
        raise HTTPException(410, "cikti silinmis")
    return FileResponse(
        path,
        media_type=engine.mime_for(path),
        filename=path.name,
        headers={"Cache-Control": "no-store", "X-Content-Type-Options": "nosniff"},
    )


@app.delete("/api/conv/jobs/{job_id}", status_code=204)
async def job_delete(job_id: str):
    job = JOBS.get(job_id)
    if not job:
        raise HTTPException(404, "is bulunamadi")
    if job["status"] == "running":
        raise HTTPException(409, "is calisiyor; bitmesini bekle")
    _purge(job_id)
