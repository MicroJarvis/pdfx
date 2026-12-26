import { isTauri } from "@tauri-apps/api/core";
import { geometryVersion } from "../ipc/region";

export function Reader() {
  return (
    <div className="reader">
      <header>
        <strong>PDFX</strong>
        <span>{isTauri() ? "桌面预览" : "浏览器预览"}</span>
      </header>
      <main>
        <svg width="110" height="128" viewBox="0 0 110 128" aria-hidden="true">
          <g stroke="currentColor" strokeWidth="2" strokeLinejoin="round">
            <rect x="14" y="15" width="74" height="99" rx="6" fill="#dfeae4" transform="rotate(-9 51 64)" />
            <rect x="26" y="11" width="74" height="99" rx="6" fill="white" />
            <path d="M39 30h26M39 43h48M39 51h48M39 59h37M39 85h48M39 93h30" />
            <path d="M39 72h48" stroke="#e4b442" strokeWidth="8" />
          </g>
        </svg>
        <h1>尚未打开文档</h1>
        <p>当前为阅读器开发预览，暂不支持加载 PDF。</p>
      </main>
      <footer>
        <span>本地模式</span>
        <code>{geometryVersion}</code>
      </footer>
    </div>
  );
}
