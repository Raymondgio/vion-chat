// The one part still in JavaScript: pdf.js is a JavaScript library. Returns the text of each
// page, or, for a scan, pictures of the first pages.
export async function readPdf(buffer, limit) {
  const pdfjs = await import('./vendor/pdf.min.mjs');
  pdfjs.GlobalWorkerOptions.workerSrc = new URL('./vendor/pdf.worker.min.mjs', import.meta.url).href;
  const task = pdfjs.getDocument({ data: buffer, wasmUrl: new URL('./vendor/wasm/', import.meta.url).href });
  try {
    const pdf = await task.promise;
    const texts = [];
    for (let n = 1; n <= pdf.numPages; n++) {
      const { items } = await (await pdf.getPage(n)).getTextContent();
      texts.push(items.map((i) => i.str + (i.hasEOL ? '\n' : '')).join(''));
    }
    // Scans can carry a few stray characters, so a handful per page does not count as text.
    if (texts.join('').replace(/\s/g, '').length >= 20 * pdf.numPages) return { total: pdf.numPages, texts };
    const pages = [];
    let thumb = '';
    for (let n = 1; n <= Math.min(pdf.numPages, limit); n++) {
      const page = await pdf.getPage(n);
      const size = page.getViewport({ scale: 1 });
      const viewport = page.getViewport({ scale: 1600 / Math.max(size.width, size.height) });
      const canvas = Object.assign(document.createElement('canvas'), { width: Math.round(viewport.width), height: Math.round(viewport.height) });
      await page.render({ canvas, viewport }).promise;
      pages.push(canvas.toDataURL('image/jpeg', 0.8));
      if (!thumb) {
        const small = Object.assign(document.createElement('canvas'), { width: Math.round(canvas.width / 5), height: Math.round(canvas.height / 5) });
        small.getContext('2d').drawImage(canvas, 0, 0, small.width, small.height);
        thumb = small.toDataURL('image/jpeg', 0.75);
      }
      canvas.width = canvas.height = 0; // frees the memory on a phone right away
    }
    return { total: pdf.numPages, pages, thumb };
  } finally { await task.destroy(); }
}
