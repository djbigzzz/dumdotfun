// Serves the built folder (dist) at http://127.0.0.1:4173/graduate/ to look at it the way
// the site will serve it: as plain files under a sub-path. Run `npm run build` first.
//
//   node serve.mjs            (port 4173)
//   node serve.mjs 5000       (another port)

import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(fileURLToPath(new URL('.', import.meta.url)), 'dist');
const prefix = '/graduate/';
const port = Number(process.argv[2] ?? 4173);
const types = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.json': 'application/json',
  '.ico': 'image/x-icon',
};

createServer(async (request, response) => {
  const path = decodeURIComponent(new URL(request.url ?? '/', 'http://localhost').pathname);
  if (path === '/' || path === '/graduate') {
    response.writeHead(302, { location: prefix }).end();
    return;
  }
  if (!path.startsWith(prefix)) {
    response.writeHead(404, { 'content-type': 'text/plain' }).end('Not found. The page is at /graduate/');
    return;
  }
  const relative = path.slice(prefix.length) || 'index.html';
  const file = normalize(join(root, relative));
  if (file !== root && !file.startsWith(root + sep)) {
    response.writeHead(403).end();
    return;
  }
  try {
    const body = await readFile(file);
    response.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream', 'cache-control': 'no-store' }).end(body);
  } catch {
    response.writeHead(404, { 'content-type': 'text/plain' }).end('Not found');
  }
}).listen(port, '127.0.0.1', () => {
  console.log(`Serving dist at http://127.0.0.1:${port}${prefix}`);
});
