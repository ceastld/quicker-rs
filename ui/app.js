let action = structuredClone(sample),
  mode = "design",
  selected = 2,
  query = "",
  varsTab = false;
const past = [],
  future = [],
  body = () => programs()[scopeIndex] ?? rootBody();
const actionName = () => action.presentation?.title || rootBody().name || "未命名动作";
const num = (n) => String(n).padStart(2, "0");
const modal = $("#modal");
let toastTimer,
  targetSlot = null;
function toast(message) {
  $("#toast").textContent = message;
  $("#toast").classList.add("visible");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => $("#toast").classList.remove("visible"), 2500);
}
function render() {
  const scroll = ["#canvas", "#items", ".timeline", ".inspector", ".library"].map((k) => [
    k,
    $(k)?.scrollTop || 0,
  ]);
  for (const b of document.querySelectorAll("nav button")) {
    b.classList.toggle("active", b.dataset.do === mode);
    b.setAttribute("aria-pressed", b.dataset.do === mode);
  }
  document.title =
    actionName() + " · " + (mode === "design" ? "动作设计器" : "动作执行器") + " | Quicker Studio";
  $("#workspace").className = mode;
  $("#workspace").innerHTML = mode === "design" ? designer() : runner();
  for (const [k, y] of scroll) if ($(k)) $(k).scrollTop = y;
  updateTools();
}
function updateTools() {
  $('[data-do="run"]').innerHTML = running
    ? ico("stop") + "停止"
    : ico("play", 16) + (mode === "execute" && report ? "重新运行" : "运行") + "<kbd>F5</kbd>";
  $("#state").textContent =
    mode === "design" ? "仅在本页编辑 · Ctrl + S 导出动作" : "内存模式 · 不操作真实桌面";
  for (const name of ["undo", "redo"])
    if ($('[data-do="' + name + '"]'))
      $('[data-do="' + name + '"]').disabled = !(name === "undo" ? past : future).length;
}
const snapshot = () => ({ action: structuredClone(action), selected, scopeIndex });
let lastField;
function change(fn, keep = false, field) {
  const merge = field && lastField === field;
  lastField = field;
  const old = merge ? null : snapshot();
  fn();
  if (old) past.push(old);
  if (past.length > 60) past.shift();
  future.length = 0;
  report = null;
  current = -1;
  selected = Math.min(selected, rows().length - 1);
  if (keep) {
    const next = document.createElement("template");
    next.innerHTML = canvas();
    const node = $(".node.chosen"),
      fresh = next.content.querySelector(".node.chosen");
    if (node && fresh) {
      node.className = fresh.className;
      node.innerHTML = fresh.innerHTML;
    }
    updateTools();
  } else render();
}
function restore(from, to) {
  if (!from.length) return;
  to.push(snapshot());
  ({ action, selected, scopeIndex } = from.pop());
  report = null;
  varsTab = false;
  render();
}
function show(title, content, commit, label = "确定") {
  modal.innerHTML = `<form><div class="heading"><h2>${title}</h2>${btn("close", "close", "关闭")}</div>${content}
 <div class="message" role="alert" tabindex="-1"></div>${commit ? `<div class="actions"><button type="button" data-do="close">取消</button><button class="primary">${label}</button></div>` : ""}</form>`;
  modal.querySelector("form").onsubmit = (e) => {
    e.preventDefault();
    if (!commit) return;
    try {
      commit();
      modal.close();
    } catch (err) {
      modal.querySelector(".message").textContent = err.message;
      modal.querySelector(".message").focus();
    }
  };
  modal.showModal();
}
function validateStep(s, depth = 0) {
  if (depth > 32 || typeof s?.stepRunnerKey !== "string")
    throw Error("请检查 stepRunnerKey 和步骤嵌套层数");
  if (!s.stepRunnerKey.trim() || Object.hasOwn(Object.prototype, op(s))) throw Error("执行器名称无效");
  for (const key of ["inputParams", "outputParams"]) {
    if (s[key] != null && (Array.isArray(s[key]) || typeof s[key] !== "object"))
      throw Error(key + " 需要是对象");
  }
  for (const k of ["ifSteps", "elseSteps"])
    if (s[k] != null) {
      if (!Array.isArray(s[k])) throw Error(k + " 应为数组");
      s[k].forEach((v) => validateStep(v, depth + 1));
    }
}
function decode(json) {
  const expand = (v) => (typeof v === "string" ? JSON.parse(v) : v);
  const root = expand(json.itemData ?? json);
  const obj = expand(root.operationPayload ?? root);
  const payload = obj.steps ? obj : expand(obj.Data ?? obj.data);
  if (!Array.isArray(payload?.steps)) throw Error("需要包含 steps 数组的 Quicker 组合动作");
  assertScope(payload);
  return root.operationPayload
    ? { ...root, operationPayload: payload }
    : { operationType: "xAction", operationPayload: payload };
}
function loadAction(value) {
  const valid = decode(value);
  change(() => {
    action = valid;
    scopeIndex = -1;
    selected = body().steps.length ? 0 : -1;
    varsTab = false;
    query = "";
    clearTimeout(toastTimer);
    $("#toast").classList.remove("visible");
    mode = "design";
  });
}
function source(s) {
  show(
    s ? "步骤 JSON" : "动作 JSON",
    `<textarea class="source" aria-label="JSON 源码" spellcheck="false">${esc(JSON.stringify(s || action, null, 2))}</textarea>`,
    () => {
      const obj = JSON.parse($(".source").value);
      if (!s) return loadAction(obj);
      validateStep(obj);
      const r = rows()[selected];
      change(() => {
        r.block[r.index] = obj;
      });
    },
    "应用修改",
  );
}
function pick(where) {
  targetSlot = where;
  show(
    "添加步骤",
    '<input id="filterSteps" type="search" placeholder="搜索步骤" aria-label="筛选步骤" autofocus><div class="picker">' +
      library() +
      "</div>",
  );
}
function gotoPath(frame) {
  const path = frame?.path;
  scopeIndex = runnerScope(frame);
  const n = rows().findIndex((r) => r.path === path);
  if (n >= 0) selected = n;
  mode = "design";
  varsTab = false;
  render();
  $(".chosen")?.scrollIntoView({ block: "center" });
}
const commands = {
  newSub() {
    editProgram();
  },
  renameSub() {
    editProgram(body());
  },
  deleteSub: removeProgram,
  new() {
    show(
      "新建动作",
      '<label>动作名称<input id="newTitle" maxlength="80" value="新动作" required></label>',
      () => {
        const name = $("#newTitle").value.trim();
        if (!name) throw Error("请填写动作名称");
        loadAction({
          operationType: "xAction",
          presentation: { title: name },
          operationPayload: { steps: [], variables: [] },
        });
      },
      "新建",
    );
    $("#newTitle").select();
  },
  design() {
    mode = "design";
    render();
  },
  execute() {
    if (report || running) {
      mode = "execute";
      render();
    } else run();
  },
  run,
  props() {
    varsTab = false;
    render();
  },
  vars() {
    varsTab = true;
    render();
  },
  undo() {
    restore(past, future);
  },
  redo() {
    restore(future, past);
  },
  append() {
    const steps = body().steps;
    const terminal = steps.at(-1);
    pick(
      terminal && op(terminal) === "stop"
        ? { block: steps, index: steps.length - 1, before: true }
        : null,
    );
  },
  close() {
    modal.close();
  },
  addvar() {
    variable();
  },
  json() {
    source();
  },
  stepjson(r) {
    source(r.s);
  },
  rename() {
    show(
      "修改动作名称",
      `<input aria-label="动作名称" required maxlength="80" id="name" value="${esc(actionName())}">`,
      () => {
        const name = $("#name").value.trim();
        if (!name) throw Error("请输入名称");
        change(() => {
          action.presentation = { ...action.presentation, title: name };
          if (rootBody().name) rootBody().name = name;
        });
      },
    );
  },
  up(r) {
    move(r, -1);
  },
  down(r) {
    move(r, 1);
  },
  duplicate(r) {
    change(() => insert(structuredClone(r.s), r));
  },
  delete(r) {
    if (r) change(() => r.block.splice(r.index, 1));
  },
  sample() {
    loadAction(structuredClone(sample));
    selected = 2;
    data = { ...examples };
    inputTab = "selection";
    render();
    toast("已恢复示例，可撤销动作修改");
  },
  import() {
    $("#file").click();
  },
  export() {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(
      new Blob([JSON.stringify(action, null, 2)], { type: "application/json" }),
    );
    link.download = actionName().replace(/[\\/:*?"<>|]/g, "_") + ".json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 15000);
  },
  resetinput() {
    data[inputTab] = examples[inputTab];
    report = null;
    render();
  },
  clear() {
    data[inputTab] = "";
    report = null;
    render();
    $("#testinput").focus();
  },
  all() {
    current = -1;
    render();
  },
  next() {
    if (report && current < report.frames.length - 1) selectFrame(current + 1);
  },
  prev() {
    if (current > 0) selectFrame(current - 1);
  },
  editstep() {
    gotoPath(report.frames[current]);
  },
  fix() {
    gotoPath(report.error);
  },
  async copy() {
    const text = readable(report.returnValue ?? report.outputs);
    try {
      await navigator.clipboard.writeText(text);
      toast("已复制结果");
    } catch {
      const r = document.createRange();
      r.selectNodeContents($(".returned"));
      window.getSelection().removeAllRanges();
      window.getSelection().addRange(r);
      toast("已选中结果，请按 Ctrl+C 复制");
    }
  },
};
function move(r, n) {
  if (!r || !r.block[r.index + n]) return;
  change(() => {
    r.block.splice(r.index, 1);
    r.block.splice(r.index + n, 0, r.s);
    focusStep(r.s);
  });
}
function selectFrame(n) {
  current = n;
  render();
  $(".trace.chosen")?.scrollIntoView({ block: "nearest" });
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  const { do: cmd, row, add: key, branch, kind, frame, input } = b.dataset;
  const r = rows()[selected];
  if (running && cmd !== "run") {
    toast("请先停止运行");
    return;
  }
  if (b.dataset.bind) return bindVariable(r.s, b.dataset.bind, b.dataset.out === "1");
  if (cmd) {
    if (cmd === "close") e.preventDefault();
    if (cmd.startsWith("var-")) variable(Number(cmd.slice(4)));
    else commands[cmd]?.(r);
  } else if (row != null) {
    selected = Number(row);
    varsTab = false;
    render();
    $(".chosen")?.focus({ preventScroll: true });
  } else if (key) {
    const where = modal.open ? targetSlot : r && op(r.s) === "stop" ? { ...r, before: true } : r;
    modal.close();
    add(key, where);
  } else if (branch) {
    const [n, k] = branch.split(":");
    pick({ parent: rows()[n].s, branch: k });
  } else if (kind) {
    const def = spec(r.s)[3][kind];
    const v = param(r.s.inputParams, kind) ?? def[1];
    const prev = suggestedVariable(def) || body().variables.at(-1);
    if (!v?.varKey && !prev) return bindVariable(r.s, kind, false);
    change(() => {
      const params = (r.s.inputParams ??= {});
      params[parameterKey(params, kind)] = v?.varKey ? (def[1]?.varKey ? "" : def[1]) : V(prev.key);
    });
  } else if (input) {
    inputTab = input;
    render();
  } else if (frame != null) selectFrame(Number(frame));
});
$("#file").onchange = async (e) => {
  const file = e.target.files[0];
  e.target.value = "";
  if (!file) return;
  try {
    if (file.size > 1048576) throw Error("请选择不超过 1 MiB 的动作");
    loadAction(JSON.parse(await file.text()));
    toast("已导入动作");
  } catch (err) {
    toast(err.message);
  }
};
document.addEventListener("focusout", () => {
  lastField = null;
});
document.addEventListener("change", (e) => {
  if (e.target.id === "scope") return switchScope(Number(e.target.value));
  if (e.target.matches("[data-field]:not(textarea),#enabled")) editField(e.target);
});
document.addEventListener("input", (e) => {
  const el = e.target;
  if (el.matches("textarea[data-field]")) editField(el);
  if (el.id === "filterSteps") $(".picker").innerHTML = library(el.value);
  if (el.id === "query") {
    query = el.value;
    $("#items").innerHTML = library(query);
  }
  if (el.id === "testinput") {
    data[inputTab] = el.value;
    report = null;
    current = -1;
    $("#lines").textContent = countInput();
    $(".execution").outerHTML = timeline();
    $(".outputPanel").outerHTML = resultPanel();
    updateTools();
  }
});
document.addEventListener("keydown", (e) => {
  if (modal.open || e.isComposing) return;
  const editing = e.target.matches("input,textarea,select");
  const key = e.key.toLowerCase();
  if (key === "f5" || (e.ctrlKey && key === "enter")) {
    e.preventDefault();
    if (editing) e.target.blur();
    run();
    return;
  }
  if (e.ctrlKey && key === "s") {
    e.preventDefault();
    if (editing) e.target.blur();
    commands.export();
    return;
  }
  if (editing || running) return;
  if (mode === "execute") {
    if (key === "arrowup") commands.prev();
    if (key === "arrowdown") commands.next();
    if (key === "escape") commands.design();
    return;
  }
  if (key === "/") {
    e.preventDefault();
    $("#query").focus();
  }
  if (e.ctrlKey && ["z", "y"].includes(key)) {
    e.preventDefault();
    key === "y" || e.shiftKey ? commands.redo() : commands.undo();
  }
  if (key === "delete") commands.delete(rows()[selected]);
  if (key === "arrowup" || key === "arrowdown") {
    e.preventDefault();
    const offset = key === "arrowup" ? -1 : 1;
    if (e.altKey) move(rows()[selected], offset);
    else if (rows()[selected + offset]) {
      selected += offset;
      varsTab = false;
      render();
      $(".chosen")?.focus();
    }
  }
});
let drag;
document.addEventListener("dragstart", (e) => {
  const b = e.target.closest("[data-row],[data-add]");
  if (!b) return;
  drag = b.dataset.add || rows()[b.dataset.row];
  e.dataTransfer.setData("text/plain", b.textContent);
});
function clearDrop() {
  document.querySelectorAll(".above,.below").forEach((el) => el.classList.remove("above", "below"));
}
document.addEventListener("dragover", (e) => {
  const b = e.target.closest("[data-row],.append");
  if (!drag || !b) return;
  e.preventDefault();
  clearDrop();
  b.classList.add(e.clientY < b.getBoundingClientRect().top + b.offsetHeight / 2 ? "above" : "below");
});
document.addEventListener("dragend", () => {
  drag = null;
  clearDrop();
});
document.addEventListener("drop", (e) => {
  const b = e.target.closest("[data-row],.append");
  if (!drag || !b) return;
  e.preventDefault();
  const dest = rows()[b.dataset.row];
  if (dest) dest.before = b.classList.contains("above");
  const from = drag;
  drag = null;
  clearDrop();
  if (typeof from === "string") return add(from, dest);
  if (
    dest &&
    (from === dest ||
      dest.path === from.path ||
      dest.path.startsWith(from.path + ".") ||
      dest.path.startsWith(from.path + "·"))
  )
    return;
  change(() => {
    from.block.splice(from.index, 1);
    if (dest) dest.index = dest.block.indexOf(dest.s);
    insert(from.s, dest);
  });
});
document.querySelectorAll("[data-i]").forEach((el) => (el.outerHTML = ico(el.dataset.i)));
render();
if (location.hash === "#run") run();
