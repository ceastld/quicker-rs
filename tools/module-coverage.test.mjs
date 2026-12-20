import { strict as assert } from 'node:assert';
import test from 'node:test';
import { inventory, audit, localSources } from './module-coverage.mjs';

// 负例均只修改内存副本，测试可在没有 Next 检出的机器执行。
const sources = localSources();
const model = 'crates/engine/src/model.rs';
const keys = [...sources.get(model).match(/const\s+MODULES[^=]*=\s*&\[([\s\S]*?)\];/)[1]
  .matchAll(/"([a-z0-9_-]+)"/g)].map(m => m[1]);
const inv = { keys: [...keys,'screenrecording','autocadcontrol'], category: new Map() };
function change(path, pattern, value) {
  const changed = new Map(sources);
  changed.set(path, sources.get(path).replace(pattern, value));
  assert.notEqual(changed.get(path), sources.get(path));
  return changed;
}
const item = (key, files=sources) => audit(inv,files).find(row=>row.key===key);

test('分别列出注释、报告事件、功能、缺失和排除', () => {
  const rows = audit(inv,sources);
  assert.deepEqual(rows.filter(r=>r.declared && !r.handled), []);
  assert.equal(item('comment').status, '跳过');
  assert.equal(item('log').status, '报告事件');
  assert.equal(item('tableoperation').status, '有实现');
  assert.equal(item('screenrecording').status, '缺失');
  assert.equal(item('autocadcontrol').status, '排除');
  assert.equal(item('waitclipboardchange').proof.kind, '动作');
  assert.ok(item('waitclipboardchange').additionalProof.some(p => p.kind === '拒绝'));
  assert.equal(item('basic-ocr').proof.kind, '条件');
  assert.equal(item('showtext').proof.kind, '拦截');
  assert.equal(item('reportprogress').proof.kind, '控件');
});

test('目录别名或规范键漂移必须重审', () => {
  assert.throws(()=>inventory({}, ''), /别名/);
  const catalog = Object.fromEntries(['if','if-only','loop','sys:if','sys:simpleif','sys:each'].map(k=>[k,{name:'test'}]));
  assert.throws(()=>inventory(catalog,''),/规范键/);
});

test('编译声明移除或重复时拒绝生成报告', () => {
  assert.throws(()=>audit(inv, change(model, /"assign",/, '')),/不一致/);
  assert.throws(()=>audit(inv, change(model, /"assign",/, '"assign","assign",')),/重复/);
});

test('孤立的字符串、函数和测试代码不能算作实现', () => {
  const noRoute = change('src/flow.rs', /"showwaitwin"/g, '"fake"');
  noRoute.set('src/flow.rs',noRoute.get('src/flow.rs') + '\n// "showwaitwin" => self.progress.execute()');
  assert.equal(item('showwaitwin',noRoute).status,'仅声明');
  const fakeHandler = change('crates/engine/src/images.rs', /"readqrcode"\s*=>\s*qr::read\(&p\)/, '"readqrcode" => Ok(Values::new())');
  assert.equal(item('readqrcode',fakeHandler).status,'仅声明');
  const noBehavior = change('crates/engine/src/images/qr.rs', /detect_grids\(/g, 'not_a_handler(');
  assert.equal(item('readqrcode',noBehavior).status,'待复核');
  const noTest = change('crates/engine/tests/images.rs', /fn qr_unicode_roundtrip_with_quiet_zone_and_logo/, 'fn removed');
  assert.throws(()=>audit(inv,noTest),/测试证据失效/);
});
