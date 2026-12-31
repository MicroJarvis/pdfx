import { createRoot } from "react-dom/client";
import "../src/reader/reader.css";

function Fixture() {
  return <div className="reader"><header className="tab-bar">
    <img className="brand-mark" src="pdfx-brand-mark.png" alt="" aria-hidden="true" />
    <strong>PDFX</strong>
    <div className="document-tabs" />
  </header></div>;
}

createRoot(document.querySelector("#root")).render(<Fixture />);
window.setTimeout(() => {
  try {
  const image = document.querySelector(".brand-mark");
  const title = document.querySelector(".tab-bar > strong");
  const imageRect = image.getBoundingClientRect();
  const style = getComputedStyle(title);
  const checks = {
    imageLoaded: image.complete && image.naturalWidth === 128,
    imageSize: imageRect.width === 24 && imageRect.height === 24,
    titleSize: style.fontSize === "18px",
    titleWeight: style.fontWeight === "700",
    titleColor: style.color === "rgb(21, 89, 73)",
    titleSpacing: style.letterSpacing === "1.44px",
  };
  document.querySelector("#root").dataset.result = Object.values(checks).every(Boolean) ? "pass" : JSON.stringify(checks);
  } catch (error) { document.querySelector("#root").dataset.result = "error:" + error; }
}, 50);
