# Recognise speech with Parakeet TDT on ONNX Runtime, decoded in-tree

Speech recognition runs on the device with NVIDIA Parakeet TDT 0.6B v3 (int8, 670 MB). It covers English, German and 23 other European languages, and on a laptop CPU it transcribes a spoken sentence in about 0.2–0.3 s. Whisper models of similar accuracy are slower on CPU and tend to make up text when there is silence.

We run the three ONNX networks through `ort` and wrote the decoding ourselves, about 300 lines in `crates/voice/src/model.rs`. We did not use `transcribe-rs`, which supports many engines. At version 0.3.12 it pinned ONNX Runtime bindings that no longer build with Cargo 1.100. Its decoder also ignores TDT's predicted durations, which made it 2.3× slower on long recordings. The cost is that a model change means changing our decoder. Switching to another engine means a new module behind the same `Transcriber` interface.
