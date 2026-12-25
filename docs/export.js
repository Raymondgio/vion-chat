// Turns a rendered answer into a small .docx file (a zip with a few XML parts, stored uncompressed).
const encoder = new TextEncoder();
const xml = (s) => s.replace(/[\x00-\x08\x0B\x0C\x0E-\x1F\uFFFE\uFFFF]/g, '')
  .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

function run(text, style) {
  const props = `${style.code ? '<w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/>' : ''}${style.bold ? '<w:b/>' : ''}${style.italic ? '<w:i/>' : ''}`;
  const lines = text.split('\n').map((line) => `<w:t xml:space="preserve">${xml(line)}</w:t>`).join('<w:br/>');
  return `<w:r>${props && `<w:rPr>${props}</w:rPr>`}${lines}</w:r>`;
}
function inline(node, style = {}) {
  if (node.nodeType === 3) return run(style.code ? node.data : node.data.replace(/\s*\n\s*/g, ' '), style);
  if (node.nodeName === 'BR') return '<w:r><w:br/></w:r>';
  const next = {
    bold: style.bold || /^(STRONG|B|TH)$/.test(node.nodeName),
    italic: style.italic || /^(EM|I)$/.test(node.nodeName),
    code: style.code || node.nodeName === 'CODE',
  };
  return [...node.childNodes].map((child) => inline(child, next)).join('');
}
const paragraph = (runs, { style, indent = 0 } = {}) => {
  const props = `${style ? `<w:pStyle w:val="${style}"/>` : ''}${indent ? `<w:ind w:left="${indent}"/>` : ''}`;
  return `<w:p>${props && `<w:pPr>${props}</w:pPr>`}${runs}</w:p>`;
};

const BLOCKS = /^(P|UL|OL|PRE|TABLE|BLOCKQUOTE|H[1-6]|HR|DIV)$/;
// Loose text and inline tags next to each other become one paragraph.
function blocks(parent, indent = 0, prefix = '') {
  let out = '';
  let runs = '';
  const flush = () => {
    if (runs || prefix) { out += paragraph((prefix && run(prefix, {})) + runs, { indent }); prefix = ''; runs = ''; }
  };
  for (const node of parent.childNodes) {
    if (!BLOCKS.test(node.nodeName)) {
      if (node.nodeType !== 3 || node.data.trim()) runs += inline(node);
      continue;
    }
    if (node.nodeName === 'P') {
      out += paragraph((prefix && run(prefix, {})) + runs + inline(node), { indent });
      prefix = ''; runs = '';
      continue;
    }
    flush();
    if (/^H\d$/.test(node.nodeName)) out += paragraph(inline(node), { style: `Heading${Math.min(3, Number(node.nodeName[1]))}`, indent });
    else if (node.nodeName === 'UL' || node.nodeName === 'OL') {
      let number = node.start || 1;
      for (const item of node.children) {
        out += blocks(item, indent + 360, node.nodeName === 'OL' ? `${number++}. ` : '• ');
      }
    } else if (node.nodeName === 'PRE') out += paragraph(run(node.textContent.replace(/\n$/, ''), { code: true }), { indent });
    else if (node.nodeName === 'TABLE') {
      const rows = [...node.querySelectorAll('tr')];
      const columns = Math.max(1, ...rows.map((r) => r.children.length));
      const border = ['top', 'left', 'bottom', 'right', 'insideH', 'insideV'].map((s) => `<w:${s} w:val="single" w:sz="4" w:color="808080"/>`).join('');
      out += `<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders>${border}</w:tblBorders></w:tblPr>`
        + `<w:tblGrid>${`<w:gridCol w:w="${Math.floor(9000 / columns)}"/>`.repeat(columns)}</w:tblGrid>`
        + rows.map((r) => `<w:tr>${[...r.children].map((cell) => `<w:tc>${paragraph(inline(cell))}</w:tc>`).join('')}${'<w:tc><w:p/></w:tc>'.repeat(columns - r.children.length)}</w:tr>`).join('')
        + '</w:tbl><w:p/>';
    } else if (node.nodeName === 'HR') out += paragraph('');
    else out += blocks(node, node.nodeName === 'BLOCKQUOTE' ? indent + 360 : indent);
  }
  flush();
  return out;
}

const CRC = Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xEDB88320 ^ (n >>> 1) : n >>> 1;
  return n >>> 0;
});
const crc32 = (bytes) => (bytes.reduce((c, b) => CRC[(c ^ b) & 255] ^ (c >>> 8), 0xFFFFFFFF) ^ 0xFFFFFFFF) >>> 0;
const record = (size, fields) => {
  const view = new DataView(new ArrayBuffer(size));
  for (const [at, value, width = 2] of fields) view[width === 4 ? 'setUint32' : 'setUint16'](at, value, true);
  return new Uint8Array(view.buffer);
};
function zip(files) {
  const parts = [];
  const directory = [];
  let offset = 0;
  for (const [name, content] of files) {
    const label = encoder.encode(name);
    const data = encoder.encode(content);
    const common = [[0, 20], [8, 0x21], [10, crc32(data), 4], [14, data.length, 4], [18, data.length, 4], [22, label.length]];
    const local = record(30, [[0, 0x04034b50, 4], ...common.map(([at, v, w]) => [at + 4, v, w])]);
    directory.push(record(46, [[0, 0x02014b50, 4], [4, 20], ...common.map(([at, v, w]) => [at + 6, v, w]), [42, offset, 4]]), label);
    parts.push(local, label, data);
    offset += local.length + label.length + data.length;
  }
  const size = directory.reduce((n, d) => n + d.length, 0);
  const end = record(22, [[0, 0x06054b50, 4], [8, files.length], [10, files.length], [12, size, 4], [16, offset, 4]]);
  return [...parts, ...directory, end];
}

const NS = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
const heading = (n, size) => `<w:style w:type="paragraph" w:styleId="Heading${n}"><w:name w:val="heading ${n}"/>`
  + `<w:pPr><w:keepNext/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="${n - 1}"/></w:pPr><w:rPr><w:b/><w:sz w:val="${size}"/></w:rPr></w:style>`;

export function docx(element) {
  return new Blob(zip([
    ['[Content_Types].xml', '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
      + '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
      + '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
      + '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>'],
    ['_rels/.rels', '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
      + '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>'],
    ['word/_rels/document.xml.rels', '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
      + '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>'],
    ['word/styles.xml', `<?xml version="1.0" encoding="UTF-8"?><w:styles ${NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault>`
      + `<w:pPrDefault><w:pPr><w:spacing w:after="120"/></w:pPr></w:pPrDefault></w:docDefaults>${heading(1, 32)}${heading(2, 28)}${heading(3, 24)}</w:styles>`],
    ['word/document.xml', `<?xml version="1.0" encoding="UTF-8"?><w:document ${NS}><w:body>${blocks(element) || '<w:p/>'}</w:body></w:document>`],
  ]), { type: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' });
}
