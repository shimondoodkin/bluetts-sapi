"""The one change made to a model, and only in memory: the program adds two of
the step model's attention layers to its outputs, to learn when each word is
said (for highlighting). No weight or computation changes. This writes the same
thing to a file, for inspection.

    python add_attention_outputs.py vector_estimator.int8.onnx out.onnx

It is the Python form of vendor/blue-rs/src/align.rs.
"""

import sys
from pathlib import Path

OUTPUTS = [f"/vf/main_blocks.{block}/attn/Softmax_output_0" for block in (3, 9)]


def field(number: int, payload: bytes) -> bytes:
    """A protobuf length-delimited field."""
    head = bytearray()
    for value in (number << 3 | 2, len(payload)):
        while value > 0x7F:
            head.append(value & 0x7F | 0x80)
            value >>= 7
        head.append(value)
    return bytes(head) + payload


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    source, target = map(Path, sys.argv[1:])
    if source.resolve() == target.resolve():
        sys.exit("write to another file")
    # Protobuf merges a repeated `graph` field (7) into the first, so more
    # outputs (12, each a name) are simply appended to the file.
    outputs = b"".join(field(12, field(1, name.encode())) for name in OUTPUTS)
    target.write_bytes(source.read_bytes() + field(7, outputs))


if __name__ == "__main__":
    main()
