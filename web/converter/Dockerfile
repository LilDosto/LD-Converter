FROM python:3.12-slim

ENV DEBIAN_FRONTEND=noninteractive PYTHONUNBUFFERED=1 PIP_NO_CACHE_DIR=1 \
    CONV_TMP=/var/lib/conv_tmp HOME=/tmp

RUN apt-get update && apt-get install -y --no-install-recommends \
      ffmpeg \
      libreoffice-writer libreoffice-calc libreoffice-impress \
      pandoc \
      tesseract-ocr tesseract-ocr-tur tesseract-ocr-eng \
      p7zip-full qpdf poppler-utils \
      fonts-dejavu-core fonts-liberation \
      ca-certificates \
    && rm -rf /var/lib/apt/lists/* /usr/share/doc /usr/share/man

COPY requirements.txt /app/requirements.txt
RUN pip install --no-cache-dir -r /app/requirements.txt

WORKDIR /app
COPY app.py engine.py /app/
# engine_cli.py = tools/cli_math_engine.py dosyasinin birebir kopyasi; MML2OMML.XSL'i
# kendi klasorunde arar, bu yuzden veri dosyalari /app/ altina duz kopyalanir.
COPY data/MML2OMML.XSL data/unimathsymbols.txt /app/
COPY engine_cli.py /app/engine_cli.py

RUN mkdir -p /var/lib/conv_tmp && chmod 1777 /var/lib/conv_tmp

EXPOSE 8011

HEALTHCHECK --interval=30s --timeout=5s --retries=3 \
  CMD python -c "import urllib.request;urllib.request.urlopen('http://127.0.0.1:8011/api/conv/health',timeout=4)" || exit 1

CMD ["uvicorn", "app:app", "--host", "0.0.0.0", "--port", "8011", "--workers", "1", "--timeout-keep-alive", "75"]
