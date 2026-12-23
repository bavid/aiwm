"""Teach a Qwen3 model to fill one JSON template, and write it as a GGUF.

Run by AIWM (core/src/docmodel/train.rs) with the trainer's Python:

    python -I train.py job.json

Trains a small LoRA on the confirmed documents, then copies the official Q8_0
GGUF of the same model and replaces only the weights that were trained. The
tokenizer, the chat template and everything else stay as published.

Every line AIWM has to act on starts with "AIWM " followed by JSON.
"""

import json
import math
import os
import random
import shutil
import struct
import sys
from pathlib import Path

import torch
from peft import LoraConfig, get_peft_model
from safetensors import safe_open
from transformers import AutoModelForCausalLM, AutoTokenizer, BitsAndBytesConfig

# HF module name -> name of its weight in the GGUF.
TRAINED = {
    "self_attn.q_proj": "attn_q",
    "self_attn.k_proj": "attn_k",
    "self_attn.v_proj": "attn_v",
    "self_attn.o_proj": "attn_output",
    "mlp.gate_proj": "ffn_gate",
    "mlp.up_proj": "ffn_up",
    "mlp.down_proj": "ffn_down",
}
GGML_Q8_0 = 8
Q8_BLOCK = 32
Q8_BLOCK_BYTES = 34


def tell(**event):
    print("AIWM " + json.dumps(event), flush=True)


def encode(tokenizer, example, max_tokens):
    """Prompt ids and answer ids, worded exactly as llama-server words them."""
    prompt = tokenizer.apply_chat_template(
        [{"role": "user", "content": example["prompt"]}],
        tokenize=False,
        add_generation_prompt=True,
        enable_thinking=False,
    )
    prompt_ids = tokenizer(prompt, add_special_tokens=False)["input_ids"]
    answer_ids = tokenizer(example["answer"] + "<|im_end|>", add_special_tokens=False)["input_ids"]
    if len(prompt_ids) + len(answer_ids) > max_tokens:
        return None
    return prompt_ids, answer_ids


def load_model(job):
    kwargs = {"dtype": torch.bfloat16, "device_map": {"": 0}, "local_files_only": True}
    if job["load_in_4bit"]:
        kwargs["quantization_config"] = BitsAndBytesConfig(
            load_in_4bit=True,
            bnb_4bit_quant_type="nf4",
            bnb_4bit_compute_dtype=torch.bfloat16,
        )
    model = AutoModelForCausalLM.from_pretrained(job["base_dir"], **kwargs)
    model.config.use_cache = False
    model.gradient_checkpointing_enable(gradient_checkpointing_kwargs={"use_reentrant": False})
    model.enable_input_require_grads()
    lora = LoraConfig(
        r=job["rank"],
        lora_alpha=job["rank"],
        lora_dropout=0.05,
        target_modules=[name.split(".")[1] for name in TRAINED],
        task_type="CAUSAL_LM",
    )
    return get_peft_model(model, lora)


def train(model, examples, job):
    params = [p for p in model.parameters() if p.requires_grad]
    for p in params:
        p.data = p.data.float()
    optimizer = torch.optim.AdamW(params, lr=job["learning_rate"], weight_decay=0.01)
    steps = job["epochs"] * len(examples)
    warmup = max(1, steps // 20)

    def rate(step):
        if step < warmup:
            return (step + 1) / warmup
        return 0.5 * (1 + math.cos(math.pi * (step - warmup) / max(1, steps - warmup)))

    schedule = torch.optim.lr_scheduler.LambdaLR(optimizer, rate)
    order = random.Random(job["seed"])
    torch.manual_seed(job["seed"])
    model.train()
    step = 0
    for _ in range(job["epochs"]):
        for prompt_ids, answer_ids in order.sample(examples, len(examples)):
            ids = torch.tensor([prompt_ids + answer_ids], device="cuda")
            with torch.autocast("cuda", dtype=torch.bfloat16):
                # Only the answer is learnt, so only its logits are needed.
                logits = model(input_ids=ids, logits_to_keep=len(answer_ids) + 1).logits
            loss = torch.nn.functional.cross_entropy(
                logits[0, :-1].float(), torch.tensor(answer_ids, device="cuda")
            )
            if not torch.isfinite(loss):
                raise RuntimeError("the training diverged (loss is not a number)")
            loss.backward()
            torch.nn.utils.clip_grad_norm_(params, 1.0)
            optimizer.step()
            schedule.step()
            optimizer.zero_grad(set_to_none=True)
            step += 1
            tell(event="step", step=step, steps=steps, loss=round(loss.item(), 4))


def lora_deltas(model, scale):
    """GGUF tensor name, HF weight name, and what training added to it."""
    state = {k: v for k, v in model.state_dict().items() if ".lora_A." in k}
    full = model.state_dict()
    for key, a in state.items():
        b = full[key.replace(".lora_A.", ".lora_B.")]
        path = key.split(".lora_A.")[0].removeprefix("base_model.model.")
        layer, module = path.removeprefix("model.layers.").split(".", 1)
        yield f"blk.{layer}.{TRAINED[module]}.weight", f"{path}.weight", (a, b, scale)


def gguf_tensors(path):
    """Name -> (dimensions, type, absolute offset) of a GGUF file."""
    sizes = {0: 1, 1: 1, 2: 2, 3: 2, 4: 4, 5: 4, 6: 4, 7: 1, 10: 8, 11: 8, 12: 8}
    with open(path, "rb") as f:

        def read(fmt):
            return struct.unpack("<" + fmt, f.read(struct.calcsize("<" + fmt)))[0]

        def string():
            return f.read(read("Q"))

        def value(kind):
            if kind == 8:
                return string()
            if kind == 9:
                inner, count = read("I"), read("Q")
                if inner in sizes:
                    f.seek(sizes[inner] * count, 1)
                else:
                    for _ in range(count):
                        value(inner)
                return None
            raw = f.read(sizes[kind])
            return int.from_bytes(raw, "little")

        if f.read(4) != b"GGUF" or read("I") != 3:
            raise RuntimeError(f"{path} is not a GGUF file of version 3")
        n_tensors, n_values = read("Q"), read("Q")
        alignment = 32
        for _ in range(n_values):
            key = string()
            v = value(read("I"))
            if key == b"general.alignment":
                alignment = v
        found = {}
        for _ in range(n_tensors):
            name = string().decode()
            dims = [read("Q") for _ in range(read("I"))]
            found[name] = (dims, read("I"), read("Q"))
        start = (f.tell() + alignment - 1) // alignment * alignment
    return {name: (dims, kind, start + offset) for name, (dims, kind, offset) in found.items()}


def q8_0(weight):
    """ggml's Q8_0: blocks of 32 values, an f16 scale and 32 signed bytes each."""
    blocks = weight.float().reshape(-1, Q8_BLOCK)
    scale = blocks.abs().amax(dim=1, keepdim=True) / 127
    inverse = torch.where(scale > 0, 1 / scale, torch.zeros_like(scale))
    scaled = blocks * inverse
    # C's roundf: halves away from zero, unlike torch.round.
    values = (scaled.abs() + 0.5).floor() * scaled.sign()
    out = torch.empty((blocks.shape[0], Q8_BLOCK_BYTES), dtype=torch.uint8)
    out[:, :2] = scale.half().cpu().view(torch.uint8)
    out[:, 2:] = values.to(torch.int8).cpu().view(torch.uint8)
    return out.numpy().tobytes()


def base_weights(base_dir):
    """Reads single weights out of the published safetensors files."""
    index = Path(base_dir) / "model.safetensors.index.json"
    files = json.loads(index.read_text(encoding="utf-8"))["weight_map"]
    opened = {}

    def get(name):
        file = files[name]
        if file not in opened:
            opened[file] = safe_open(Path(base_dir) / file, framework="pt", device="cuda")
        return opened[file].get_tensor(name)

    return get


def write_gguf(model, job):
    out = Path(job["out_gguf"])
    unfinished = out.with_suffix(".part")
    shutil.copyfile(job["base_gguf"], unfinished)
    tensors = gguf_tensors(unfinished)
    weight_of = base_weights(job["base_dir"])
    written = 0
    with open(unfinished, "r+b") as f:
        for gguf_name, hf_name, (a, b, scale) in lora_deltas(model, 1.0):
            base = weight_of(hf_name).float()
            dims, kind, offset = tensors[gguf_name]
            if kind != GGML_Q8_0 or dims != list(reversed(base.shape)):
                raise RuntimeError(f"{gguf_name} does not match the base model")
            f.seek(offset)
            f.write(q8_0(base + scale * (b.float() @ a.float())))
            written += 1
        f.flush()
        os.fsync(f.fileno())
    if written == 0:
        raise RuntimeError("the training changed nothing")
    os.replace(unfinished, out)


def main():
    job = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    tokenizer = AutoTokenizer.from_pretrained(job["base_dir"], local_files_only=True)
    encoded = [encode(tokenizer, e, job["max_tokens"]) for e in job["examples"]]
    examples = [e for e in encoded if e is not None]
    tell(event="examples", used=len(examples), too_long=len(encoded) - len(examples))
    if not examples:
        raise RuntimeError("every document is too long for this model")
    model = load_model(job)
    train(model, examples, job)
    tell(event="writing")
    with torch.no_grad():
        write_gguf(model, job)
    tell(event="done", peak_vram_mb=torch.cuda.max_memory_allocated() // 1024 // 1024)


if __name__ == "__main__":
    try:
        main()
    except torch.cuda.OutOfMemoryError:
        tell(event="error", message="the graphics card ran out of memory")
        sys.exit(1)
    except Exception as e:  # the last line AIWM shows; the traceback goes to the log
        tell(event="error", message=str(e))
        raise
