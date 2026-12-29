// Consume current Rust snapshots with production TypeScript (no mock API).
import { build } from "vite";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const root = process.argv[2];
const expectedEpoch = 1; // Fixture opens one fresh document per supervisor.
const bundle = await build({
  configFile: false, logLevel: "error",
  build: { write: false, minify: false,
    rollupOptions: { input: "acceptance:entry", output: { format: "es" } } },
  plugins: [{
    name: "acceptance",
    resolveId(id) { if (id === "acceptance:entry") return id; },
    load(id) {
      if (id === "acceptance:entry") return `
        import { layout, visible, readingPoint, project } from "/src/reader/layout.ts";
        import { annotationPosition } from "/src/reader/annotations/model.ts";
        import { parseRegion } from "/src/ipc/region.ts";
        import { parseGroundingCitations } from "/src/ipc/grounding.ts";
        globalThis.reader = { layout, visible, readingPoint, project, annotationPosition, parseRegion, parseGroundingCitations };
      `;
    }
  }]
});
const code = bundle.output.find(c => c.isEntry).code;
await import("data:text/javascript;base64," + Buffer.from(code).toString("base64"));
const { layout, visible, readingPoint, project, annotationPosition, parseRegion, parseGroundingCitations } = globalThis.reader;
const errors = [], raster = [];
const viewport = {width:32, height:32, left:0, top:0};
const read = file => JSON.parse(readFileSync(join(root, file), "utf8"));
for (let n=1; n<=10; n++) {
  const { targets, rotation } = read(n + ".json");
  const raw = read("companions/" + targets.anchors[0].docId.slice(7) + ".pdfx.json");
  for (const hit of targets.anchors) {
    const { anchorId, pageIndex, geometryVersion, docId, epoch, bbox } = hit;
    assert.equal(epoch,expectedEpoch,"snapshot epoch");
    const part = raw.annotations.find(a => a.id === anchorId);
    const [saved] = raw.anchors.find(a => a.anchor_id === part.anchors[0]).rects;
    assert.equal(saved.page, pageIndex + 1);
    assert.deepEqual(saved.rect, bbox);
    const region = parseRegion({ pageIndex, geometryVersion, bbox:saved.rect },4);
    const { citations } = parseGroundingCitations("[[cite:" + anchorId + "]] [[cite:forged]]",
      new Map([[anchorId,{...hit,evidenceId:anchorId,text:part.excerpt}]]),docId,expectedEpoch);
    assert.equal(citations[0].state,"valid");
    assert.equal(citations[0].snapshot.epoch,expectedEpoch);
    assert.deepEqual(citations[0].snapshot.bbox,bbox);
    assert.equal(citations[1].snapshot,undefined);
    // Rotate the already visual snapshot as a fixed-canvas test control.
    // The product layout does not supply a user rotation command.
    for (let turn=0; turn<4; turn++) {
      const landscape = (turn + rotation[1]/90) % 2;
      const [width,height] = landscape ? [720,540] : [540,720];
      let [l,t,r,b] = region.bbox;
      for (let i=0; i<turn; i++) [l,t,r,b] = [1-b,l,1-t,r];
      const pages = Array.from({length:4},(_,pageIndex)=>({pageIndex,width,height}));
      for (const zoom of [.75,1,1.125,2]) for (const dpr of [1,1.25,2]) {
        const strip = layout(pages,zoom,32,32);
        const target = annotationPosition(strip,viewport,{pageIndex,bbox:[l,t,r,b]});
        const landed = readingPoint(strip,{...viewport,...target});
        assert.equal(landed.index,pageIndex);
        const [row] = visible(strip,{...viewport,...target},{zoom,dpr}).filter(a => a.page.pageIndex===pageIndex);
        const [w,h] = row.tiles[0].fullSize;
        const scale = 96*zoom/72;
        const delta = Math.max(Math.abs(target.left+16-20-(l+r)*width*scale/2),
          Math.abs(target.top+16-40-height*scale*(1+(t+b)/2)),
          ...[l,r].map(u=>Math.abs(row.width*u-width*u*scale)),
          ...[t,b].map(v=>Math.abs(row.height*v-height*v*scale)));
        errors.push(delta);
        raster.push(Math.max(...[l,r].map(u=>Math.abs(Math.round(w*u)-width*u*scale*dpr)),
          ...[t,b].map(v=>Math.abs(Math.round(h*v)-height*v*scale*dpr))));
        const start = { ...viewport, top: Math.round(strip.rows[3].top+50), left:30 };
        const restored = project(strip, viewport, readingPoint(strip,start));
        assert.ok(Math.abs(restored.top-start.top)<=1 && Math.abs(restored.left-start.left)<=1);
      }
    }
  }
}
for (const [name,values] of [["CSS",errors],["raster",raster]]) {
  values.sort((x,y)=>x-y);
  assert.equal(values.length,960);
  assert.ok(values.at(-1) <= 1);
  console.log(name,values.length,"P95",values[911],"max",values.at(-1));
}
