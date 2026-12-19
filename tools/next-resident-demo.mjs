// 仅供本机集成测试。用 Next 自带的组合动作示例补充内存工作台，原仓库保持只读。
import { resolve } from "node:path";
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
console.log("Next 常驻执行器联调", workspace.origin);
