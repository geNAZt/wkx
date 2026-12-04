import * as pdfjsLib from 'pdfjs-dist';
import pdfWorkerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';

pdfjsLib.GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

export interface RenderedPdfResult {
  file: File;
  width: number;
  height: number;
  pageCount: number;
}

export async function renderPdfToPng(
  file: File,
  pageNum = 1,
): Promise<RenderedPdfResult> {
  const buf = await file.arrayBuffer();
  const doc = await pdfjsLib.getDocument({ data: new Uint8Array(buf) }).promise;
  try {
    const clampedPage = Math.max(1, Math.min(pageNum, doc.numPages));
    const page = await doc.getPage(clampedPage);
    const baseViewport = page.getViewport({ scale: 1 });
    const maxDim = Math.max(baseViewport.width, baseViewport.height, 1);
    const scale = Math.min(2.5, 3200 / maxDim);
    const viewport = page.getViewport({ scale });

    const canvas = document.createElement('canvas');
    canvas.width = Math.round(viewport.width);
    canvas.height = Math.round(viewport.height);
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      throw new Error('Could not initialize 2D canvas context for PDF rendering.');
    }

    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, canvas.width, canvas.height);

    await page.render({ canvasContext: ctx, viewport, canvas }).promise;

    const blob = await new Promise<Blob | null>((resolve) =>
      canvas.toBlob((b) => resolve(b), 'image/png'),
    );
    if (!blob) {
      throw new Error('Failed to encode rendered PDF page as PNG.');
    }

    const baseName = file.name.replace(/\.pdf$/i, '') || 'floor-plan';
    const pngName = doc.numPages > 1 ? `${baseName}-p${clampedPage}.png` : `${baseName}.png`;
    return {
      file: new File([blob], pngName, { type: 'image/png' }),
      width: canvas.width,
      height: canvas.height,
      pageCount: doc.numPages,
    };
  } finally {
    await doc.cleanup();
  }
}
