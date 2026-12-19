// 同步 WASM 调用隔离在专用 Worker 中，取消时直接终止 Worker。
let modulePromise;
self.onmessage = async ({ data }) => {
  try {
    if (typeof data === "string") {
      modulePromise = WebAssembly.compile(Uint8Array.from(atob(data), (c) => c.charCodeAt(0)));
      await modulePromise;
      return;
    }
    let virtual = 0;
    const env = {
      now_ms: () => performance.now() + virtual,
      wall_ms: () => Date.now() + virtual,
      offset_minutes: (ms) => -new Date(ms).getTimezoneOffset(),
      random_word: () => crypto.getRandomValues(new Uint32Array(1))[0],
      wait_ms: (ms) => {
        virtual += ms;
      },
    };
    const wasm = new WebAssembly.Instance(await modulePromise, { env }).exports;
    const bytes = new TextEncoder().encode(JSON.stringify(data));
    if (bytes.length > 1048576) throw Error("动作与输入合计不能超过 1 MiB");
    const start = performance.now();
    const ptr = wasm.prepare(bytes.length);
    new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
    const out = wasm.execute();
    const ms = performance.now() - start;
    if (wasm.output_size() > 8388608) throw Error("结果超过 8 MiB，请缩小输入");
    const json = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, out, wasm.output_size()));
    postMessage({ ...JSON.parse(json), ms, virtual });
  } catch (e) {
    postMessage({ ok: false, error: { message: e.message }, frames: [] });
  }
};
