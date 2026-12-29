// Only injected into the debug reader-smoke WebView.
(async () => {
  const invoke = (...args) => window.__TAURI_INTERNALS__.invoke(...args);
  const log = (report, passed = null) => invoke("smoke_exit", { report, passed });
  const find = selector => document.querySelector(selector);
  const all = selector => [...document.querySelectorAll(selector)];
  const button = text => all("button").find(b => b.textContent.trim() === text || b.getAttribute("aria-label") === text);
  const check = (ok, label) => { if (!ok) throw Error(label); };
  const delay = ms => invoke("smoke_delay", { ms });
  async function wait(label, test) {
    const until = Date.now() + 6000; while (Date.now() < until) {
      if (test()) return;
      await delay(50);
    }
    throw Error(label);
  }
  async function click(text) {
    const get = () => typeof text === "function" ? text() : button(text);
    await wait("click " + text, () => get() && !get().disabled);
    get().click();
    await delay(120);
  }
  async function input(selector, value) {
    await wait(selector, () => find(selector));
    const node = find(selector);
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(node), "value").set.call(node, value);
    node.dispatchEvent(new Event(node.tagName === "SELECT" ? "change" : "input", { bubbles: true }));
    await delay(200);
  }
  const page = n => find('section[aria-label="第 ' + n + ' 页"]');
  const current = n => find("nav span")?.textContent.startsWith(n + " /");
  const home = () => click("文献库");
  const close = () => click(() => find(".close-tab"));
  const digest = () => find("footer code")?.title;
  const localButton = () => find('tr[data-file-name="origin.pdf"] .paper-library-open');
  async function checkWebLinks(write) {
    const query = "linkproof";
    const hits = await invoke("paper_library_search", { query });
    check(hits.length === 26, "web link fixtures");
    const links = new Map();
    for (const { docId, matchSource, matchSummary } of hits) {
      check(matchSource === "body" && matchSummary.startsWith(query + " "), "web link snippet");
      const url = matchSummary.slice(query.length + 1);
      links.set(docId, url);
      if (write) {
        await invoke("paper_library_edit_metadata", { docId, edit: { title: url } });
        await invoke("paper_library_edit_metadata", { docId, edit: { tags: [url] } });
      }
    }
    if (write) {
      const docId = hits[0].docId;
      for (const edit of [
        { title: "https://example.org/a/-/b→/data/demo/secret.pdf" },
        { tags: ["https://example.org/a/-/b **/usr/local/share/demo/secret.pdf**"] },
        { title: "https://example.org/@alice/library/paper.pdf→/data/demo/secret.pdf" },
        { tags: ["https://example.org/a;b/home/doc**/usr/demo/secret.pdf**"] },
        { title: "https://example.org/a'/data/secret.pdf" },
        { tags: ["https://example.org/a*/data/secret.pdf"] },
        { title: "https://example.org/a*C:/demo/secret.pdf" },
        { tags: ["https://example.org/a'D:\\demo\\secret.pdf"] },
        { title: "https://example.org/a'%2Fdata%2Fsecret.pdf" },
        { tags: ["https://example.org/a*%5Cdemo%5Csecret.pdf"] },
      ]) {
        const rejected = await invoke("paper_library_edit_metadata", { docId, edit }).then(() => false, () => true);
        check(rejected, "mixed path edit must fail");
      }
    }
    const list = await invoke("paper_library_list");
    await input('[type="search"]', query);
    await wait("web link results", () => all("tbody tr").length === links.size);
    for (const [docId, url] of links) {
      const item = list.find(entry => entry.docId === docId);
      check(item.title === url && item.tags.length === 1 && item.tags[0] === url, "web link IPC");
      const row = find('tr[data-file-name="' + item.fileName + '"]');
      check(row.querySelector(".paper-library-open").title === url &&
        row.querySelector(".library-tags").title === url &&
        row.innerText.includes("正文 · " + query + " " + url), "web link list and hints");
      await click(() => row.querySelector('[aria-haspopup="dialog"]'));
      check(find("#metadata-title").value === url && find('dialog input[aria-label="标签 1"]').value === url,
        "web link editor");
      await click("取消");
    }
    await input('[type="search"]', "");
  }
  async function checkLegacyPrivacy() {
    const list = await invoke("paper_library_list");
    check(!JSON.stringify(list).includes("secret.pdf"), "redacted list IPC");
    for (const [query, count] of [["quasar", 1], ["redtest", 57]]) {
      const hits = await invoke("paper_library_search", { query });
      check(hits.length === count && !JSON.stringify(hits).includes("secret.pdf"), "redacted search IPC");
      await input('[type="search"]', query);
      await wait("redacted results", () => all("tbody tr").length === count && all("tbody tr").every(row =>
        row.innerText.includes("正文匹配（已隐藏路径）") && row.innerText.includes("#one,two") && row.innerText.includes("#IEEE/ACM")));
      for (const row of all("tbody tr")) {
        check(!row.outerHTML.includes("secret.pdf"), "redacted cells, hints and labels");
        check(row.querySelector(".paper-library-open").title === "—" &&
          row.querySelector(".library-tags").title === "one,two · IEEE/ACM", "safe tooltips");
        await click(() => row.querySelector('[aria-haspopup="dialog"]'));
        check(find("dialog") && all("dialog input").every(el => !el.value.includes("secret.pdf")), "redacted editor");
        await click("取消");
      }
    }
    await input('[type="search"]', "");
  }
  async function setup() {
    await wait("start", () => button("连接 Zotero"));
    check(all("th").map(th => th.innerText).join("|") === "标题|作者|期刊 / 会议|年份|阅读进度|操作", "six columns");
    if (window.smokeMode.endsWith("-restart")) {
      await checkLegacyPrivacy();
      await checkWebLinks(true);
    }
    await click("连接 Zotero");
    if (window.smokeMode.endsWith("-create")) {
      await wait("403", () => find('[role="alert"]'));
      check(find('[role="alert"]').textContent.includes("高级"), "actionable disabled");
      await click("连接 Zotero");
    }
    await click("授权 storage");
    await input("select", "COLL0002");
    check(!button("Zotero Fixture"), "collection excludes");
    await input("select", "COLL0001");
    for (const term of ["Fixture", "Ada", "synthetic", "Offline Studies", "2025", "10.1234/demo", "2412.12345v3"]) {
      await input('[type="search"]', term);
      check(button("Zotero Fixture"), "search " + term);
    }
    await input('[type="search"]', "");
    await click("查看 PDF");
    await wait("choose", () => button("Copy 1.pdf") && button("Other.pdf"));
    await input("select", "");
  }
  async function open(source) {
    await click(source === "local" ? localButton : source === "other" ? "Other.pdf" : "Copy 1.pdf");
    await wait("open " + source, () => digest() && find(".viewport canvas"));
    check(find(".paper-tab [role=tab][aria-selected=true]").dataset.fileName ===
      ({ local: "origin.pdf", zotero: "Copy 1.pdf", other: "Other.pdf" })[source], "source " + source);
    await delay(450);
  }
  async function chat(other) {
    if (!button("AI 问答")) await click("侧栏");
    await click("AI 问答");
    check(!find(".agent-message"), "foreign chat");
    await input(".agent-compose textarea", other ? "SeparateQuestion" : "SharedQuestion");
    await click("发送");
    await wait("reply", () => find(".agent-message.assistant")?.textContent.includes(other ? "SeparateReply" : "SharedReply"));
  }
  async function drag(selector, x, y, endX, endY) {
    const layer = find(selector);
    layer.setPointerCapture = () => {};
    const box = page(1).getBoundingClientRect();
    for (const [type, u, v] of [["pointerdown",x,y],["pointermove",endX,endY],["pointerup",endX,endY]]) {
      layer.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 1,
        clientX: box.left + box.width*u, clientY: box.top + box.height*v }));
    }
    await delay(300);
  }
  async function note(kind, color, label) {
    await click(kind);
    await click(color);
    await input(".annotation-editor textarea", "**" + label + "**");
    await click("保存批注");
    await wait(label, () => all(".annotations strong").some(node => node.textContent === label));
    if (button("移除材料")) await click("移除材料");
  }
  async function create(fit) {
    await chat(false);
    await wait("grounded reply", () => find(".agent-message button.grounding-citation"));
    const process = find("details.agent-process");
    check(process && !process.open && process.textContent.includes("Review"), "collapsed process");
    await click(() => process.querySelector("summary"));
    check(process.open && process.innerText.includes("Review"), "expanded process");
    await click("添加到批注");
    await wait("answer annotation", () => find(".annotations article")?.textContent.includes("SharedReply"));
    for (const [y, color] of [[.206,"粉"],[.228,"蓝"]]) {
      if (!find(".selection-strip-overlay")) await click("划词");
      await drag(".selection-strip-overlay", .097,y,.31,y+.003);
      await note("高亮",color,color);
    }
    await click("框选");
    await drag(".page-overlay",.08,.19,.52,.34);
    await click("固定");
    await wait("first portal", () => find(".entity-portal img")?.naturalWidth > 0);
    await note("区域批注","绿","Region");
    await click("浏览");
    await click(fit ? "适应页宽" : () => find(".zoom-percent"));
    await delay(350);
    await click("下一页");
    await wait("page 2", () => current(2));
    await delay(650);
  }
  async function verify(fit) {
    await wait("portal image", () => find(".entity-portal img")?.naturalWidth > 0);
    check(all(".entity-portal").length === 1 && find(".entity-portal img").alt.includes("第 1 页"), "one portal");
    check(current(2) && (button("适应页宽").getAttribute("aria-pressed") === "true") === fit, "reading state");
    const zoom = find(".viewport").dataset.zoom;
    check(fit || zoom === "1", "custom zoom");
    const img = find(".entity-portal img");
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalWidth; canvas.height = img.naturalHeight;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(img,0,0);
    const ink = ctx.getImageData(0,0,canvas.width,canvas.height).data.filter((v,i) => i%4 === 0 && v < 200).length;
    check(ink > 100, "portal pixels");
    const docId = digest();
    const data = await invoke("paper_library_load_state", { docId });
    check(data.point.index === 1 && data.portal.pageIndex === 0 &&
      data.portal.bbox.every((v,i) => Math.abs(v-[.08,.19,.52,.34][i]) < .004), "portal geometry");
    if (!button("AI 问答")) await click("侧栏");
    await click("AI 问答");
    check(find(".agent-message.assistant")?.textContent.includes("SharedReply") &&
      find(".agent-message.user")?.textContent.includes("SharedQuestion") && all(".agent-message").length === 2, "shared transcript");
    await click("批注");
    check(all(".annotations article strong").length === 3, "markdown");
    const result = { docId, zoom, mode: data.zoomMode, page: data.point.index, portal: data.portal, ink };
    await click("上一页");
    await wait("page 1", () => current(1) && page(1)?.querySelector("canvas") && find(".annotation-layer path"));
    await delay(300);
    check([...page(1).querySelectorAll("canvas")].some(tile => tile.getContext("2d")
      .getImageData(0, 0, tile.width, tile.height).data.some((v,i) => i%4 === 3 && v === 255)), "painted PDF");
    check(all(".annotation-layer path[data-kind=answer]").length === 1, "answer location");
    check(all(".annotations article").some(n => n.textContent.includes("SharedReply")), "answer restored");
    const paths = all(".annotation-layer path:not([data-kind=answer])");
    check(paths.length === 3 && paths.every(p => p.getBoundingClientRect().width > 5), "drawn paths");
    const marks = paths.map(p => [p.dataset.kind, p.getAttribute("fill"),p.getAttribute("d")]).sort();
    check(marks.some(m => m[1]==="#ee77a2") && marks.some(m => m[1]==="#479bf5") && marks.some(m => m[0]==="region"), "colors");
    await click("下一页");
    await delay(550);
    return { ...result, marks };
  }
  try {
    const [first, phase] = window.smokeMode.split("-");
    const fit = first === "zotero";
    const second = fit ? "local" : "zotero";
    await log(window.smokeMode);
    if (phase === "reopen") {
      await wait("library reopened", () => button("连接 Zotero"));
      await checkWebLinks(false);
      return await log("web links persisted", true);
    }
    await setup();
    if (phase === "create") {
      if (!fit) await click("添加文件夹");
      await open(first);
      await create(fit);
      const firstID = digest();
      await home();

      if (fit) await click("添加文件夹");
      const row = localButton().closest("tr");
      await wait("verified source", () => row.cells[1].innerText === "Ada Doe" &&
        row.cells[2].innerText === "Journal of Offline Studies" && row.cells[3].innerText === "2025");
      check(!document.body.innerText.includes("Other Name") && !row.innerText.includes("origin.pdf"), "first author only");
      await click("编辑");
      await input('dialog [aria-label="标题"]', "Edited local title");
      await input('[aria-label="期刊 / 会议"]', "Edited venue");
      await input('[aria-label="年份"]', "2024");
      await input('[aria-label="作者"]', "Saved Author");
      await click("添加标签");
      await input('[aria-label="标签 1"]', "doi:10.1234/demo");
      await click("保存信息");
      await wait("metadata suggestion", () => find(".zotero-item").textContent.includes("DOI 候选"));
      await click("仅关联题录");
      await wait("relation", () => button("解除关联"));
      await open(second);
      check(digest() === firstID && all(".paper-tab").length === 1, "single tab");
      await verify(fit);
      await close();
      await input("select", "COLL0001");
      await input('[type="search"]', "evaluated");
      await wait("full text", () => find(".zotero-item")?.textContent.includes("正文"));
      await input('[type="search"]', "");
      await input("select", "");
      await log("watch-ready");
      await wait("watch event", () => find('tr[data-file-name="event.pdf"]'));
      await log("watch-added");
      await open("local");
      await home();
      await open("other");
      check(all(".paper-tab").length === 2, "different bytes need separate tabs");
      check(digest() !== firstID && !find(".annotation-layer path, .entity-portal"), "different digest");
      await chat(true);
      await invoke("paper_library_edit_metadata", { docId: digest(), edit: {
        author: "", venue: "", publishedYear: "", title: "", tags: [],
      } });
      await close();
      await close();
    } else {
      await open("other");
      const otherId = digest();
      const other = (await invoke("paper_library_list")).find(row => row.docId === otherId);
      check(!other.title && !other.author && !other.venue && other.publishedYear === null && !other.tags.length,
        "explicit blanks after restart, re-verification and open");
      if (!button("AI 问答")) await click("侧栏");
      await click("AI 问答");
      check(find(".agent-message.assistant")?.textContent.includes("SeparateReply") && !find(".entity-portal"), "separate history");
      await close();
    }
    check(button("解除关联") && button("Edited local title") && document.body.innerText.includes("Saved Author")
      && document.body.innerText.includes("Edited venue") && document.body.innerText.includes("2024")
      && document.body.innerText.includes("#doi:10.1234/demo"), "edits and explicit relation");
    await open(second);
    const snapshot = await verify(fit);
    await close();
    await delay(500);
    await log("result " + JSON.stringify(snapshot),true);
  } catch (e) { await log(String(e) + " " + document.body.innerText.slice(0,750),false); }
})();
