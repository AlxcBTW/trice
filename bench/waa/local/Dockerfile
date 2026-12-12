# A slim WAA container for a local run: WAA's windows-local base (dockur/windows)
# plus Python 3.9 and the evaluators' dependencies, without the Navi agent's
# models (CUDA, GroundingDINO, OmniParser; about 15 GB) that Trice does not use.
# Build context: the WindowsAgentArena checkout, with bench/waa overlaid on client/.
FROM python:3.9-slim AS py
FROM windowsarena/windows-local:latest
RUN apt-get update && apt-get install -y --no-install-recommends dos2unix libgl1 libglib2.0-0 libsndfile1 ffmpeg fuse tesseract-ocr git \
    && rm -rf /var/lib/apt/lists/*
COPY --from=py /usr/local /usr/local
RUN ln -sf /usr/local/bin/python /usr/bin/python && ln -sf /usr/local/bin/pip /usr/bin/pip
COPY local/requirements-slim.txt /tmp/req.txt
RUN pip install --no-cache-dir torch==2.2.0 torchvision==0.17.0 --extra-index-url https://download.pytorch.org/whl/cpu
RUN pip install --no-cache-dir -r /tmp/req.txt requests tenacity pyOpenSSL anytree
RUN pip install --no-cache-dir borb==2.1.25
RUN playwright install-deps chromium >/dev/null 2>&1 || true
# dev mode, as WAA's Dockerfile-WinArena: the setup folder is /shared, served to the VM.
COPY src/win-arena-container/vm/setup/. /shared/
COPY src/win-arena-container/vm/unattend-files/dev_win11x64-enterprise-eval.xml /run/assets/win11x64-enterprise-eval.xml
ENV FOLDER_NAME=shared DEPLOY_MODE=dev
COPY patches/patch_setup.py /tmp/patch_setup.py
RUN python /tmp/patch_setup.py /shared
COPY src/win-arena-container/client /client
COPY src/win-arena-container/entry_setup.sh /entry_setup.sh
COPY src/win-arena-container/start_client.sh /start_client.sh
COPY src/win-arena-container/start_vm.sh /start_vm.sh
COPY src/win-arena-container/entry.sh /entry.sh
RUN find / -maxdepth 3 -type f -name "*.sh" -exec dos2unix {} \; && chmod +x /*.sh
ENV YRES=900 XRES=1440 RAM_SIZE=8G CPU_CORES=8 VERSION=win11x64-enterprise-eval DISK_SIZE=30G
ENV ARGUMENTS="-qmp tcp:0.0.0.0:7200,server,nowait"
ENTRYPOINT ["/bin/bash", "-c"]
