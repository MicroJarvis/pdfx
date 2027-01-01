// PDFium supplied both the painted tile and every candidate, including any
// false positives. Translate every candidate (no test-side graphics filter).
export function mixedPage({ page, blocks, raster, regions }, rgba, route, packet) {
  const image = document.createElement("canvas");
  image.width = raster?.[0] ?? page.width;
  image.height = raster?.[1] ?? page.height;
  image.getContext("2d").putImageData(new ImageData(Uint8ClampedArray.from(atob(rgba), c => c.charCodeAt(0)), image.width), 0, 0);
  const translations = ["衡量模型性能", "我们比较三组实验结果。", "图一：三组实验的得分。"];
  const translated = blocks.map(({ source, ...block }, i) => ({ ...block, hash: String(i), terms: "",
    cached: raster ? "研究表明该方法提高了模型精度。".repeat(Math.ceil(source.length / 42)).slice(0,Math.max(2,Math.floor(source.length / 3))) : translations[["Measuring", "We compare", "Figure"].findIndex(prefix => source.startsWith(prefix))] ?? "误盖图表" }));
  return {
    // Present each native orientation as an isolated one-page paper.
    doc: { docId: "sha256:" + (page.pageIndex+1).toString(16).padStart(64,"0"), pageCount: 1,
      lastPageIndex: 0, pages: [{ ...page, pageIndex: 0 }] },
    plan: { pageIndex: 0, geometryVersion: page.geometryVersion, route, blocks: translated },
    raster(key, { viewRev, tileOrigin, zoom, dpr }) {
      const fullSize = [page.width, page.height].map(n => Math.round(n*(4/3*zoom)*dpr));
      const canvas = document.createElement("canvas");
      const width = canvas.width = Math.min(1024,fullSize[0]-tileOrigin[0]);
      const height = canvas.height = Math.min(1024,fullSize[1]-tileOrigin[1]);
      const g = canvas.getContext("2d");
      g.drawImage(image,-tileOrigin[0],-tileOrigin[1],...fullSize);
      return packet(key, { pageIndex: 0, viewRev, tileOrigin, fullSize, width, height },g.getImageData(0,0,width,height).data);
    },
    async compare(original, masked, painted, unclipped, restored) {
      const section = document.querySelector('[aria-label="PDF 原址译文"] section');
      const r = section.getBoundingClientRect();
      const project = ([l,t,u,b]) => {
        for (let i=0; i<page.pdfRotate; i+=90) [l,t,u,b]=[1000-b,l,1000-t,u];
        return [r.left+l*r.width/1000, r.top+t*r.height/1000, r.left+u*r.width/1000, r.top+b*r.height/1000];
      };
      const labels = regions.text.map(project);
      const textInk = labels.map(()=>0);
      const charts = (regions.protected ?? []).map(project);
      const objects = regions.objects?.map(project) ?? charts;
      const protectedInk = charts.map(() => 0), damage = charts.map(() => 0);
      const markers = (regions.markers ?? []).map(([x,y]) => project([x-1,y-1,x+6,y+7]));
      const masks = [...section.querySelectorAll(".page-ink")];
      const inside = el => {
        const a = el.getBoundingClientRect();
        return objects.some(([l,t,u,b]) => a.left<u && a.right>l && a.top<b && a.bottom>t);
      };
      const pixels = async ({png,stamp}) => {
        const img=new Image();
        img.src="data:image/png;base64,"+png;
        await img.decode();
        if (img.naturalWidth!==innerWidth || img.naturalHeight!==innerHeight || r.top<6)
          throw Error("Unexpected screenshot dimensions or overlapping witness");
        const canvas=document.createElement("canvas");
        canvas.width=img.width; canvas.height=img.height;
        const g=canvas.getContext("2d");
        g.drawImage(img,0,0);
        const witness=g.getImageData(3,3,1,1).data;
        if (witness.join()!==[stamp,123,187,255].join()) throw Error("Stale screenshot "+stamp+" observed "+witness.join());
        return new Uint32Array(g.getImageData(0,0,img.width,img.height).data.buffer);
      };
      const [a,m,c,free,back] = await Promise.all([original, masked, painted, unclipped, restored].map(pixels));
      const reference = boxes => {
        if (!boxes) return null;
        const paper = document.createElement("canvas");
        paper.width=image.width; paper.height=image.height;
        const ctx=paper.getContext("2d");
        ctx.fillStyle="white"; ctx.fillRect(0,0,paper.width,paper.height);
        for (let [l,t,u,b] of boxes) {
          for (let i=0;i<page.pdfRotate;i+=90) {
            const height=i%180===0 ? 792 : 612;
            [l,t,u,b]=[height-b,l,height-t,u];
          }
          ctx.drawImage(image,l,t,u-l,b-t,l,t,u-l,b-t);
        }
        const canvas=document.createElement("canvas");
        canvas.width=innerWidth; canvas.height=innerHeight;
        const g=canvas.getContext("2d");
        g.fillStyle="white"; g.fillRect(0,0,innerWidth,innerHeight);
        g.drawImage(paper,Math.round(r.left),Math.round(r.top),Math.round(r.width),Math.round(r.height));
        return new Uint32Array(g.getImageData(0,0,innerWidth,innerHeight).data.buffer);
      };
      // Independently labelled in PDF points, including an antialiasing margin.
      // Compare the original Chrome frame directly with both mask and paint.
      let review;
      if (regions.review) {
        const counts = [], damage = [];
        for (let i=0;i<50;i++) {
          const left = i < 25 ? 50 : 293, baseline = 52 + (i%25)*14;
          const [l,t,u,b] = project([(left-2)*1000/612,(baseline-9)*1000/792,
            (left+15)*1000/612,(baseline+3)*1000/792]);
          let ink = 0, changed = 0;
          for (let y=Math.ceil(t);y<b;y++) for (let x=Math.ceil(l);x<u;x++) {
            const idx = y*innerWidth+x;
            if (a[idx]===0xffffffff) continue;
            ink++;
            if (a[idx]!==c[idx] || a[idx]!==m[idx]) changed++;
          }
          counts.push(ink);
          damage.push(changed);
        }
        const sum = values => values.reduce((a,b)=>a+b,0);
        review = { covered:counts.filter(n => n>0).length, ink:sum(counts),
          ink026:counts[25], changed:sum(damage), changed026:damage[25] };
      }
      const rules=reference(regions.rules);
      const email=reference(page.pdfRotate===270 ? regions.email270 ?? regions.email : regions.email);
      let ruleInk=0,ruleDamage=0,unrelated=0,clipped=0,unstable=0;
      const orphan = new Set();
      let area=0,changed=0,exterior=0,erased=0,newInk=0,source=0,residual=0,translatedInk=0;
      const examples=[];
      for (let y=Math.floor(r.top);y<r.bottom;y++) for (let x=Math.floor(r.left);x<r.right;x++) {
        const idx=y*innerWidth+x;
        const contains = ([l,t,u,b]) => x>=l && x<u && y>=t && y<b;
        const zone = charts.findIndex(contains);
        if (zone >= 0) {
          area++;
          if (a[idx]!==0xffffffff) protectedInk[zone]++;
          if (a[idx]!==c[idx] || a[idx]!==m[idx]) { changed++; damage[zone]++; }
        } else if (a[idx]!==c[idx]) {
          exterior++;
          if (m[idx]===c[idx]) erased++; else newInk++;
        }
        // The normal frame must match both the unconstrained text and an
        // independent frame after restoring the original clipping style.
        if (c[idx]!==free[idx]) clipped++;
        if (c[idx]!==back[idx]) unstable++;
        const rule = rules && rules[idx]!==0xffffffff && a[idx]!==0xffffffff;
        if (rule) {
          ruleInk++;
          if (m[idx]!==a[idx] || c[idx]!==a[idx]) ruleDamage++;
        }
        if (!labels.some(contains)) continue;
        if (m[idx]!==c[idx]) {
          translatedInk++;
          labels.forEach((box,i) => { if (contains(box)) textInk[i]++; });
        }
        // These annotated prose regions have white paper. Count even 254 gray.
        if (a[idx]===0xffffffff) continue;
        if (rule || email?.[idx]===a[idx]) { unrelated++; continue; }
        source++;
        if (m[idx]===a[idx]) {
          residual++;
          markers.forEach((box,i) => { if (contains(box)) orphan.add(i); });
          if (examples.length<4) examples.push([x,y]);
        }
      }
      const rendered = [...section.querySelectorAll(".page-paragraph")].filter(p =>
      [...p.querySelectorAll(".page-ink > span")].some(span => span.textContent.trim())).length;
      const completeText = masks.map(el => el.textContent).join("") === translated.map(b => b.cached).join("");
      return { rendered, textInk, protectedInk, damage, completeText, review, candidates:blocks.length, angle:page.pdfRotate, zoom:Number(section.closest(".viewport").dataset.zoom), chartInk:masks.filter(inside).length,
        chartMasks:[...section.querySelectorAll(".page-mask")].filter(inside).length,unstable,
        ruleInk,ruleDamage,unrelated,clipped,rect:[r.left,r.top,r.width,r.height], area,changed,exterior,erased,newInk,source,residual,translatedInk,
        markers:markers.length,orphan:orphan.size,examples,lines:masks.length,expected:blocks.flatMap(b=>b.lines).length,
        translated:raster ? undefined : translations.map(text => masks.some(el => el.textContent===text)),
        visible:r.top>=0 && r.bottom<=innerHeight && r.left>=0 && r.right<=innerWidth };
    },
  };
}
