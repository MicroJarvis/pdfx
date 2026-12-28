// PDFium supplied both the painted tile and every candidate, including any
// false positives. Translate every candidate (no test-side graphics filter).
export function mixedPage({ page, chart, blocks }, rgba, route, packet) {
  const image = document.createElement("canvas");
  image.width = page.width;
  image.height = page.height;
  image.getContext("2d").putImageData(new ImageData(Uint8ClampedArray.from(atob(rgba), c => c.charCodeAt(0)), page.width), 0, 0);
  const translations = ["衡量模型性能", "我们比较三组实验结果。", "图一：三组实验的得分。"];
  const translated = blocks.map(({ source, ...block }, i) => ({ ...block, hash: String(i), terms: "",
    cached: translations[["Measuring", "We compare", "Figure"].findIndex(prefix => source.startsWith(prefix))] ?? "误盖图表" }));
  return {
    // Present each native orientation as an isolated one-page paper.
    doc: { docId: "sha256:" + String(page.pageIndex+1).repeat(64), pageCount: 1,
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
    async compare(original, painted) {
      const section = document.querySelector('[aria-label="PDF 原址译文"] section');
      const r = section.getBoundingClientRect();
      const [l,t,u,b] = chart.map((n,i) => i%2 ? r.top+n*r.height : r.left+n*r.width);
      const masks = [...section.querySelectorAll(".page-ink")];
      const inside = masks.filter(el => {
        const a = el.getBoundingClientRect();
        return a.left<u && a.right>l && a.top<b && a.bottom>t;
      });
      const pixels = async data => {
        const img=new Image();
        img.src="data:image/png;base64,"+data;
        await img.decode();
        const canvas=document.createElement("canvas");
        canvas.width=img.width; canvas.height=img.height;
        const g=canvas.getContext("2d");
        g.drawImage(img,0,0);
        return new Uint32Array(g.getImageData(0,0,img.width,img.height).data.buffer);
      };
      const [a,c] = await Promise.all([pixels(original),pixels(painted)]);
      let area=0,changed=0,exterior=0;
      for (let y=Math.floor(r.top);y<r.bottom;y++) for (let x=Math.floor(r.left);x<r.right;x++) {
        const idx=y*innerWidth+x;
        if (x>=l && x<u && y>=t && y<b) {
          area++;
          if (a[idx]!==c[idx]) changed++;
        } else if (a[idx]!==c[idx]) exterior++;
      }
      return { angle:page.pdfRotate, zoom:Number(section.closest(".viewport").dataset.zoom), chartMasks:inside.length,
        area,changed,exterior, translated:translations.map(text => masks.some(el => el.textContent===text)),
        visible:r.top>=0 && r.bottom<=innerHeight && r.left>=0 && r.right<=innerWidth };
    },
  };
}
