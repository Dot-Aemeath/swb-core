"""Replay inference with the same bucket widths and batch sizes as SWBNetV3."""
import torch
from swbrain.net.model_v3 import SWBNetV3, N_TOKENS


class OrderedNet(SWBNetV3):
    # Outside a capture this is the standard model, including during updates.
    _phase = None

    def encode_trunk(self, *args, **kwargs):
        if self._phase == "heads":
            return self.ln_f(self._features), *self._tail
        return super().encode_trunk(*args, **kwargs)

    def _rollout_blocks(self, x, key, present, legal):
        if self._phase != "input":
            return super()._rollout_blocks(x, key, present, legal)
        required = x.new_zeros((len(x), N_TOKENS + 1), dtype=torch.int32)
        actions = legal.int()
        for slots in (self.a_src, self.a_tgt):
            required.scatter_add_(1, slots.expand_as(actions), actions)
        keep = present | (required[:, :N_TOKENS] != 0)
        order = keep.int().argsort(dim=1, descending=True, stable=True)
        self._stage = (x, key, order, keep.sum(1))
        return x


class RolloutGraph:
    """A collector-local cache. Do not reuse after weights or batch size change."""

    def __init__(self, model):
        self.model = model
        self.blocks = {}
        self.stream = torch.cuda.Stream()
        self.input_graph = None

    def eval(self):
        self.model.eval()
        return self

    def _capture(self, fn):
        graph = torch.cuda.CUDAGraph()
        graph.capture_begin(capture_error_mode="thread_local")
        try:
            value = fn()
        finally:
            graph.capture_end()
        graph.replay()
        return graph, value

    def _init(self, obs, oracle, legal):
        self.static = (obs.clone(), oracle.clone(), legal.clone())
        model = self.model
        # Warm CUDA kernels before entering capture.
        model(*self.static)
        model._phase = "input"
        try:
            self.input_graph, (_, *tail) = self._capture(
                lambda: model.encode_trunk(self.static[0], self.static[2]))
            model._features = torch.zeros_like(model._stage[0])
            model._tail = tail
            model._phase = "heads"
            self.head_graph, self.outputs = self._capture(lambda: model(*self.static))
        finally:
            model._phase = None

    @torch.inference_mode()
    def __call__(self, obs, oracle, legal):
        if self.model.training:
            raise RuntimeError("rollout requires model.eval()")
        current = torch.cuda.current_stream()
        self.stream.wait_stream(current)
        with torch.cuda.stream(self.stream), torch.autocast("cuda", dtype=torch.bfloat16,cache_enabled=False):
            if self.input_graph is None:
                self._init(obs, oracle, legal)
            else:
                for buf, src in zip(self.static,(obs, oracle, legal)):
                    if buf.shape!=src.shape or buf.dtype!=src.dtype:
                        raise ValueError("collector input shape or dtype changed")
                    buf.copy_(src)
                self.input_graph.replay()
            x, key, order, lengths = self.model._stage
            output = self.model._features.zero_()
            lower = 0
            for width in (32,48,64,N_TOKENS):
                rows = ((lengths > lower) & (lengths <= width)).nonzero().flatten()
                lower = width
                if not rows.numel():
                    continue
                shape = (width,len(rows))
                if shape not in self.blocks:
                    selected = rows.clone()

                    def project():
                        slots = order[selected,:width]
                        batch = selected[:,None]
                        packed = x[batch,slots]
                        mask = key[batch,0,0,slots][:,None,None,:]
                        output[batch,slots] = self.model._run_blocks(packed,mask)

                    graph, _ = self._capture(project)
                    self.blocks[shape] = selected, graph
                else:
                    selected, graph = self.blocks[shape]
                    selected.copy_(rows)
                    graph.replay()
            self.head_graph.replay()
        current.wait_stream(self.stream)
        return self.outputs
