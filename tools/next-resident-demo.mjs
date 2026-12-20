// 仅供本机集成测试。用 Next 自带的组合动作示例补充内存工作台，原仓库保持只读。
import { resolve } from "node:path";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

if (!process.argv[2]) throw new Error("请传入 quicker-next 源码目录");
const fixture = name => import(pathToFileURL(resolve(process.argv[2], "fixtures", name)));
const { mockWorkspace } = await fixture("workspace.mjs");
const { flowContent, flowId } = await fixture("quicker.mjs");
const workspace = await mockWorkspace(5098);
workspace.rows.set(flowId, {
  ItemId: flowId,
  ItemType: 1,
  ItemData: flowContent,
  BaseRevision: 1,
  ServerTimestamp: 95,
  ReferencedItems: "[]",
  ItemMetadata: JSON.stringify({ title: "整理选中文本" })
});
// 原样放入 Next 仓库已有的三个公开动作。仅在回环测试服务内存中使用。
for (const [i, title] of ["清理选中文本", "剪贴板网址去重", "目录文件清单"].entries()) {
  const source = readFileSync(resolve(process.argv[2], "examples", title + ".json"), "utf8");
  const action = JSON.parse(source);
  if (!action.id || action.operationType !== "xAction" || workspace.rows.has(action.id)) {
    throw new Error("Next 示例标识或类型发生变化 " + title);
  }
  workspace.rows.set(action.id, {
    ItemId: action.id, ItemType: 1, ItemData: source, BaseRevision: 1,
    ServerTimestamp: 96+i, ReferencedItems: "[]", ItemMetadata: JSON.stringify({ title })
  });
}
console.log("Next 常驻执行器联调", workspace.origin);
