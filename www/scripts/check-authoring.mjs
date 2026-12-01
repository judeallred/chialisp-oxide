import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

const read = file => readFile(new URL(`../../${file}`, import.meta.url), 'utf8');
const guide = await read('docs/llms.md');
const blocks = [...guide.matchAll(/^```rust\n([\s\S]*?)^```/gm)];
assert.equal(blocks.length, 1, 'Every authoring Rust example must have an explicit freshness binding');
assert.equal(blocks[0][1], await read('puzzles/signature-payment/puzzle.rs'), 'Authoring example differs from the real corpus export');
for (const [file, link] of [['README.md', 'docs/llms.md'], ['AGENTS.md', 'docs/llms.md'], ['CLAUDE.md', 'docs/llms.md']]) {
  assert((await read(file)).includes(`](${link})`), `${file}: missing authoring entry point`);
}
// The README's size table must quote the checked-in validation report exactly.
const readme = await read('README.md');
const validation = JSON.parse(await read('corpus/validation.json'));
const sizeRows = [...readme.matchAll(/^\| `([a-z0-9-]+)` \| (\d+) \| (\d+) \| (\d+) \|$/gm)];
assert(sizeRows.length >= 5, 'README size table is missing');
for (const [, slug, rust, chialisp, rue] of sizeRows) {
  const puzzle = validation.puzzles.find(item => item.slug === slug);
  assert(puzzle, `README size table names an unknown puzzle: ${slug}`);
  const bytes = (backend) => puzzle.artifacts.find(item => item.backend === backend && item.optimize_lir).bytes;
  assert.deepEqual([Number(rust), Number(chialisp), Number(rue)], [bytes('rust_mir'), bytes('chialisp'), bytes('rue_source')], `README size row is stale: ${slug}`);
}
assert(readme.includes(`${validation.puzzles.length} puzzles`), 'README puzzle count is stale');
assert(/WIP PROTOTYPE — NOT READY FOR USE/.test(readme.split('\n').slice(0, 6).join('\n')), 'README must lead with the prototype status');
const toolchain = await read('rust-toolchain.toml');
const channel = toolchain.match(/channel\s*=\s*"([^"]+)"/)[1];
assert(guide.includes(channel), 'Authoring toolchain is stale');
assert(readme.includes(`rustup toolchain install ${channel} `) && readme.includes(`cargo +${channel} install`), 'README install commands use a stale toolchain');
for (const text of ['WIP prototype', 'Not ready for use', 'cargo chialisp-oxide check', 'cargo chialisp-oxide build',
  'cargo check', 'cargo test', '#[chialisp_oxide::puzzle]', 'unpublished', 'full simulator equality',
  'inconclusive', 'compiler preservation', '/validation/inputs/', '/validation/outputs/', '/validation/review/']) {
  assert(guide.includes(text), `Missing authoring contract: ${text}`);
}
console.log('PASS authoring guide: exact corpus export, pinned toolchain, standard discovery entry points and policy/testing boundaries');
