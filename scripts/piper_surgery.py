#!/usr/bin/env python3
"""
Conservative ONNX surgery for the Piper VITS model.

This model contains many ops that fall back to CPU on non-CPU execution
providers. Most of them are part of functional masking/padding logic whose
dynamic shapes are integral to the model's computation, so they cannot be
replaced with static constants without changing audio output. Surgery was
attempted but the model's dynamic shapes make safe rewrites very limited.

What this script does safely:
1. Replaces Shape->Gather chains only when the gathered dimension is provably
   constant for all executions of this deployment:
   - batch dimension, with --assume-batch-size (default: 1)
   - statically inferred dimensions such as the fixed channel width (192)
2. Removes orphaned Shape nodes left behind by those replacements.
3. Optionally validates the rewritten model against the original on CPU across
   multiple input lengths.
4. Reports the remaining fallback-prone ops so it is clear what is still
   inherently dynamic.

What this script does NOT attempt:
- Replacing dynamic shape/mask construction in enc_p/dp/flow
- Replacing NonZero/ScatterND/GatherND
- Replacing ConstantOfShape unless its input shape is fully literal and
  execution-invariant, which is rare in this model and not worth the risk here

Usage:
    python scripts/piper_surgery.py --analyze-only
    python scripts/piper_surgery.py models/model.onnx models/model_gpu_safe.onnx
"""

from __future__ import annotations

import argparse
import os
import sys
from collections import Counter, defaultdict

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper


FALLBACK_OPS = {
    "Shape",
    "ConstantOfShape",
    "NonZero",
    "Where",
    "Equal",
    "Expand",
    "ScatterND",
    "GatherND",
}


def parse_args() -> argparse.Namespace:
    script_dir = os.path.dirname(os.path.abspath(__file__))
    repo_root = os.path.dirname(script_dir)
    default_input = os.path.join(repo_root, "models", "model.onnx")
    default_output = os.path.join(repo_root, "models", "model_gpu_safe.onnx")

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", nargs="?", default=default_input)
    parser.add_argument("output", nargs="?", default=default_output)
    parser.add_argument("--analyze-only", action="store_true",
                        help="Print replaceable patterns and remaining fallback ops without saving")
    parser.add_argument("--assume-batch-size", type=int, default=1,
                        help="Replacement value for dim 0 when it represents batch size")
    parser.add_argument("--skip-validation", action="store_true",
                        help="Do not compare outputs against the original model")
    parser.add_argument("--enable-gather-rewrites", action="store_true",
                        help="Also rewrite provably constant Shape->Gather chains. Disabled by default because "
                             "enc_p reshape paths are still risky.")
    parser.add_argument("--enable-constantofshape-rewrites", action="store_true",
                        help="Rewrite ConstantOfShape(Shape(X)) candidates. Disabled by default because "
                             "the validation pass found output drift in this model.")
    parser.add_argument("--validation-lengths", nargs="*", type=int,
                        default=[4, 8, 12, 20, 32],
                        help="Phoneme lengths to validate with")
    parser.add_argument("--verbose", action="store_true")
    return parser.parse_args()


def build_maps(graph: onnx.GraphProto):
    output_to_node = {}
    input_to_consumers = defaultdict(list)
    initializer_map = {}

    for init in graph.initializer:
        initializer_map[init.name] = numpy_helper.to_array(init)
    for node in graph.node:
        for out in node.output:
            output_to_node[out] = node
        for inp in node.input:
            input_to_consumers[inp].append(node)

    return output_to_node, input_to_consumers, initializer_map


def get_constant_value(name: str, output_to_node, initializer_map):
    if name in initializer_map:
        return initializer_map[name]
    node = output_to_node.get(name)
    if node and node.op_type == "Constant":
        for attr in node.attribute:
            if attr.name == "value":
                return numpy_helper.to_array(attr.t)
    return None


def infer_shapes(model: onnx.ModelProto) -> dict[str, list[int | str]]:
    inferred = onnx.shape_inference.infer_shapes(model)
    tensor_shapes: dict[str, list[int | str]] = {}
    for vi in list(inferred.graph.value_info) + list(inferred.graph.input) + list(inferred.graph.output):
        dims: list[int | str] = []
        for dim in vi.type.tensor_type.shape.dim:
            if dim.dim_param:
                dims.append(dim.dim_param)
            else:
                dims.append(dim.dim_value)
        tensor_shapes[vi.name] = dims
    return tensor_shapes


def infer_types(model: onnx.ModelProto) -> dict[str, int]:
    inferred = onnx.shape_inference.infer_shapes(model)
    tensor_types: dict[str, int] = {}

    for vi in list(inferred.graph.value_info) + list(inferred.graph.input) + list(inferred.graph.output):
        tensor_types[vi.name] = vi.type.tensor_type.elem_type
    for init in model.graph.initializer:
        tensor_types[init.name] = init.data_type

    return tensor_types


def module_name(node_name: str) -> str:
    if not node_name:
        return "(unnamed)"
    if node_name.startswith("/"):
        parts = node_name.split("/")
        if len(parts) > 1 and parts[1]:
            return parts[1]
    return node_name.split("/")[0]


def summarize_fallback_ops(nodes) -> tuple[Counter, dict[str, Counter]]:
    overall = Counter()
    by_module: dict[str, Counter] = defaultdict(Counter)
    for node in nodes:
        if node.op_type in FALLBACK_OPS:
            overall[node.op_type] += 1
            by_module[module_name(node.name)][node.op_type] += 1
    return overall, by_module


def find_safe_shape_gather_replacements(model: onnx.ModelProto, batch_size: int):
    graph = model.graph
    output_to_node, input_to_consumers, initializer_map = build_maps(graph)
    tensor_shapes = infer_shapes(model)

    replacements = []
    for node in graph.node:
        if node.op_type != "Shape":
            continue

        src_shape = tensor_shapes.get(node.input[0], [])
        for consumer in input_to_consumers.get(node.output[0], []):
            if consumer.op_type != "Gather":
                continue

            index_val = get_constant_value(consumer.input[1], output_to_node, initializer_map)
            if index_val is None or index_val.size != 1:
                continue

            dim_idx = int(index_val.reshape(-1)[0])
            if dim_idx < 0:
                dim_idx += len(src_shape)
            if dim_idx < 0 or dim_idx >= len(src_shape):
                continue

            idx_shape = list(index_val.shape)
            dim_val = src_shape[dim_idx]
            reason = None
            replacement_value = None

            if dim_idx == 0:
                replacement_value = batch_size
                reason = "batch"
            elif isinstance(dim_val, int) and dim_val > 0:
                replacement_value = dim_val
                reason = "static_dim"

            if replacement_value is None:
                continue

            replacements.append({
                "shape_node": node,
                "gather_node": consumer,
                "replacement_value": replacement_value,
                "reason": reason,
                "idx_shape": idx_shape,
                "source_shape": src_shape,
                "dim_idx": dim_idx,
            })

    return replacements


def constantofshape_fill(node: onnx.NodeProto):
    for attr in node.attribute:
        if attr.name == "value":
            arr = numpy_helper.to_array(attr.t)
            return arr.reshape(()), attr.t.data_type
    return np.array(0.0, dtype=np.float32), TensorProto.FLOAT


def numpy_dtype_for_tensorproto(tensor_type: int):
    mapping = {
        TensorProto.FLOAT: np.float32,
        TensorProto.DOUBLE: np.float64,
        TensorProto.FLOAT16: np.float16,
        TensorProto.BFLOAT16: np.float32,
        TensorProto.INT64: np.int64,
        TensorProto.INT32: np.int32,
        TensorProto.INT16: np.int16,
        TensorProto.INT8: np.int8,
        TensorProto.UINT8: np.uint8,
        TensorProto.BOOL: np.bool_,
    }
    return mapping.get(tensor_type)


def find_safe_constantofshape_replacements(model: onnx.ModelProto):
    graph = model.graph
    output_to_node, input_to_consumers, _ = build_maps(graph)
    tensor_types = infer_types(model)

    replacements = []
    for node in graph.node:
        if node.op_type != "ConstantOfShape":
            continue

        shape_node = output_to_node.get(node.input[0])
        if not shape_node or shape_node.op_type != "Shape":
            continue
        if len(input_to_consumers.get(shape_node.output[0], [])) != 1:
            continue

        source_name = shape_node.input[0]
        source_type = tensor_types.get(source_name)
        fill_value, target_type = constantofshape_fill(node)
        target_np = numpy_dtype_for_tensorproto(target_type)
        if source_type is None or target_np is None:
            continue
        if numpy_dtype_for_tensorproto(source_type) is None:
            continue

        replacements.append({
            "shape_node": shape_node,
            "cos_node": node,
            "source_name": source_name,
            "source_type": source_type,
            "fill_value": fill_value.astype(target_np, copy=False),
            "target_type": target_type,
        })

    return replacements


def make_scalar_constant(name: str, output: str, tensor_type: int, value):
    np_dtype = numpy_dtype_for_tensorproto(tensor_type)
    arr = np.array(value, dtype=np_dtype)
    return helper.make_node(
        "Constant",
        inputs=[],
        outputs=[output],
        name=name,
        value=numpy_helper.from_array(arr, name=f"{output}_value"),
    )


def build_constantofshape_replacement_nodes(item, verbose: bool):
    cos = item["cos_node"]
    source_name = item["source_name"]
    source_type = item["source_type"]
    target_type = item["target_type"]
    fill_value = item["fill_value"]

    if verbose:
        print(
            f"  replace {cos.name}: ConstantOfShape(Shape({source_name})) "
            f"with arithmetic on source tensor (dtype {source_type} -> {target_type})"
        )

    nodes = []
    zero_name = f"{cos.output[0]}__zero_src"
    nodes.append(helper.make_node(
        "Sub",
        inputs=[source_name, source_name],
        outputs=[zero_name],
        name=f"{cos.name}_zero",
    ))

    current_name = zero_name
    if source_type != target_type:
        cast_name = f"{cos.output[0]}__cast"
        nodes.append(helper.make_node(
            "Cast",
            inputs=[current_name],
            outputs=[cast_name],
            name=f"{cos.name}_cast",
            to=target_type,
        ))
        current_name = cast_name

    if np.all(fill_value == 0):
        nodes[-1].output[0] = cos.output[0]
        return nodes

    scalar_name = f"{cos.output[0]}__fill"
    nodes.append(make_scalar_constant(
        name=f"{cos.name}_fill",
        output=scalar_name,
        tensor_type=target_type,
        value=fill_value,
    ))
    nodes.append(helper.make_node(
        "Add",
        inputs=[current_name, scalar_name],
        outputs=[cos.output[0]],
        name=f"{cos.name}_add_fill",
    ))
    return nodes


def apply_replacements(model: onnx.ModelProto, gather_replacements, cos_replacements, verbose: bool):
    graph = model.graph
    replacement_by_node_id = {}
    shape_ids_to_remove = set()
    stats = Counter()

    for item in gather_replacements:
        gather = item["gather_node"]
        value = item["replacement_value"]
        idx_shape = item["idx_shape"]
        reason = item["reason"]

        if verbose:
            print(
                f"  replace {gather.name}: Shape dim {item['dim_idx']} from {item['source_shape']} "
                f"-> {value} ({reason})"
            )

        const_node = helper.make_node(
            "Constant",
            inputs=[],
            outputs=[gather.output[0]],
            name=f"{gather.name}_const",
            value=helper.make_tensor(
                f"{gather.output[0]}_data",
                TensorProto.INT64,
                idx_shape,
                [value],
            ),
        )
        replacement_by_node_id[id(gather)] = [const_node]
        stats[f"shape_gather_{reason}"] += 1

    for item in cos_replacements:
        shape_ids_to_remove.add(id(item["shape_node"]))
        replacement_by_node_id[id(item["cos_node"])] = build_constantofshape_replacement_nodes(item, verbose)
        stats["constantofshape_replaced"] += 1
        stats["shape_removed_by_constantofshape"] += 1

    rewritten_nodes = []
    for node in graph.node:
        if id(node) in shape_ids_to_remove and node.op_type == "Shape":
            continue
        replacements = replacement_by_node_id.get(id(node))
        if replacements is not None:
            rewritten_nodes.extend(replacements)
        else:
            rewritten_nodes.append(node)

    # Remove Shape nodes whose outputs are now unused.
    used_inputs = {inp for node in rewritten_nodes for inp in node.input}
    shape_nodes_to_remove = {
        id(node)
        for node in rewritten_nodes
        if node.op_type == "Shape" and not any(out in used_inputs for out in node.output)
    }
    stats["shape_removed_orphaned"] = len(shape_nodes_to_remove)
    remaining_nodes = [
        node
        for node in rewritten_nodes
        if not (node.op_type == "Shape" and id(node) in shape_nodes_to_remove)
    ]

    del graph.node[:]
    graph.node.extend(remaining_nodes)
    return stats


def sample_input(length: int):
    base = np.array([0, 1, 14, 0, 31, 0, 32, 0, 2, 0], dtype=np.int64)
    tiled = np.resize(base, length).reshape(1, length)
    return {
        "input": tiled,
        "input_lengths": np.array([length], dtype=np.int64),
        "scales": np.array([0.667, 1.0, 0.8], dtype=np.float32),
    }


def validate_models(input_path: str, output_path: str, lengths: list[int]):
    import onnxruntime as ort

    orig = ort.InferenceSession(input_path, providers=["CPUExecutionProvider"])
    new = ort.InferenceSession(output_path, providers=["CPUExecutionProvider"])

    worst_diff = 0.0
    for length in lengths:
        feeds = sample_input(length)
        out_orig = orig.run(None, feeds)
        out_new = new.run(None, feeds)
        if len(out_orig) != len(out_new):
            raise RuntimeError(f"output count mismatch at length {length}")

        for idx, (lhs, rhs) in enumerate(zip(out_orig, out_new)):
            if lhs.shape != rhs.shape:
                raise RuntimeError(
                    f"output {idx} shape mismatch at length {length}: {lhs.shape} vs {rhs.shape}"
                )
            diff = float(np.max(np.abs(lhs - rhs)))
            worst_diff = max(worst_diff, diff)
            if not np.allclose(lhs, rhs, atol=1e-6, rtol=0.0):
                raise RuntimeError(f"output {idx} mismatch at length {length}, max diff={diff}")

    return worst_diff


def print_report(title: str, overall: Counter, by_module: dict[str, Counter]):
    print(f"\n=== {title} ===")
    for op, count in sorted(overall.items(), key=lambda item: (-item[1], item[0])):
        print(f"  {op}: {count}")

    print("\nBy module:")
    for module, counter in sorted(
        by_module.items(),
        key=lambda item: (-sum(item[1].values()), item[0]),
    ):
        bits = ", ".join(
            f"{op}={count}" for op, count in sorted(counter.items(), key=lambda item: (-item[1], item[0]))
        )
        print(f"  {module}: {bits}")


def main():
    args = parse_args()

    if not os.path.exists(args.input):
        print(f"Input model not found: {args.input}", file=sys.stderr)
        sys.exit(1)

    print(f"Loading model: {args.input}")
    model = onnx.load(args.input)

    before_overall, before_by_module = summarize_fallback_ops(model.graph.node)
    gather_replacements = find_safe_shape_gather_replacements(model, batch_size=args.assume_batch_size)
    cos_replacements = find_safe_constantofshape_replacements(model)

    replacement_reasons = Counter(item["reason"] for item in gather_replacements)
    print("\n=== Safe replacements identified ===")
    print(f"  total_gathers_found: {len(gather_replacements)}")
    for reason, count in sorted(replacement_reasons.items()):
        print(f"  {reason}: {count}")
    print(f"  gather_rewrites_enabled: {args.enable_gather_rewrites}")
    print(f"  constantofshape_rewrites_enabled: {args.enable_constantofshape_rewrites}")
    print(f"  constantofshape_shape_pairs: {len(cos_replacements)}")

    if args.verbose:
        for item in gather_replacements:
            print(
                f"  {item['gather_node'].name}: dim={item['dim_idx']} "
                f"shape={item['source_shape']} -> {item['replacement_value']} ({item['reason']})"
            )
        for item in cos_replacements:
            print(
                f"  {item['cos_node'].name}: Shape({item['source_name']}) -> "
                f"fill={item['fill_value']} type={item['target_type']}"
            )

    print_report("Fallback Ops Before Surgery", before_overall, before_by_module)

    if args.analyze_only:
        print(
            "\nAnalysis only. The remaining fallback ops are dynamic mask/padding/data-dependent logic; "
            "this script intentionally does not rewrite them."
        )
        return

    if not args.enable_gather_rewrites and not args.enable_constantofshape_rewrites:
        print(
            "\nNo experimental rewrite families enabled. Analysis complete. "
            "Use the enable flags only for validation-driven experiments."
        )
        return

    selected_gather_replacements = gather_replacements if args.enable_gather_rewrites else []
    selected_cos_replacements = cos_replacements if args.enable_constantofshape_rewrites else []

    if not selected_gather_replacements and not selected_cos_replacements:
        print("\nNo safe rewrites found. Not saving a new model.")
        return

    print("\nApplying conservative surgery...")
    surgery_stats = apply_replacements(
        model,
        gather_replacements=selected_gather_replacements,
        cos_replacements=selected_cos_replacements,
        verbose=args.verbose,
    )

    print("\n=== Surgery results ===")
    for key, count in sorted(surgery_stats.items()):
        print(f"  {key}: {count}")

    print(f"\nSaving to: {args.output}")
    onnx.checker.check_model(model)
    onnx.save(model, args.output)

    after_overall, after_by_module = summarize_fallback_ops(model.graph.node)
    print_report("Fallback Ops After Surgery", after_overall, after_by_module)

    if not args.skip_validation:
        print("\nValidating against original model on CPU...")
        try:
            worst_diff = validate_models(args.input, args.output, args.validation_lengths)
        except Exception:
            if os.path.exists(args.output):
                os.remove(args.output)
            raise
        print(f"Validation passed. Worst max abs diff: {worst_diff:.8f}")

    print(
        "\nRemaining fallback ops are still expected in dp/enc_p/flow. "
        "Eliminating those requires a different model export or upstream graph changes."
    )


if __name__ == "__main__":
    main()
