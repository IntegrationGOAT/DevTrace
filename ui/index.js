// DevTrace UI server.
//
// Serves the web UI and bridges HTTP requests to the daemon's Unix domain
// socket IPC. The IPC protocol (v1) is:
//   frame   = <4-byte little-endian length> <UTF-8 JSON payload>
//   request = { "version": 1, "request_id": "<uuid>", "method": "...", "params": {...} }
//   response= { "version": 1, "request_id": "<uuid>", "success": bool, "result"?, "error"? }

const http = require('node:http');
const fs = require('node:fs');
const net = require('node:net');
const path = require('node:path');
const crypto = require('node:crypto');

const PORT = parseInt(process.env.DEVTRACE_UI_PORT || '3000', 10);
const SOCKET_PATH = path.join(process.env.XDG_RUNTIME_DIR || `/run/user/${process.getuid()}`, 'devtrace.sock');
const UI_DIR = __dirname;

// Investigations completed during this UI session (simple in-memory history).
const history = [];

// ---------------------------------------------------------------- IPC bridge

function ipcRequest(method, params) {
  return new Promise((resolve, reject) => {
    const client = net.createConnection({ path: SOCKET_PATH });
    const chunks = [];
    let settled = false;

    const fail = (err) => {
      if (!settled) {
        settled = true;
        reject(err);
      }
      client.destroy();
    };

    client.on('error', (err) => {
      fail(new Error(`daemon not reachable (${err.code || err.message}) — is devtrace-daemon running?`));
    });

    client.on('connect', () => {
      const payload = Buffer.from(JSON.stringify({
        version: 1,
        request_id: crypto.randomUUID(),
        method,
        params: params || {},
      }));
      const header = Buffer.alloc(4);
      header.writeUInt32LE(payload.length, 0); // little-endian, as the daemon reads it
      client.write(Buffer.concat([header, payload]));
    });

    client.on('data', (data) => {
      chunks.push(data);
      const buf = Buffer.concat(chunks);
      if (buf.length < 4) return;
      const len = buf.readUInt32LE(0);
      if (buf.length < 4 + len) return; // wait for the full frame

      try {
        const response = JSON.parse(buf.slice(4, 4 + len).toString('utf8'));
        settled = true;
        resolve(response);
      } catch (e) {
        fail(e);
      }
      client.end();
    });

    client.on('close', () => {
      if (!settled) fail(new Error('connection to daemon closed before a response arrived'));
    });
  });
}

// Perform an IPC call and unwrap {success, result, error} into data or throw.
async function ipcCall(method, params) {
  const response = await ipcRequest(method, params);
  if (!response.success) {
    const message = response.error ? response.error.message : 'unknown daemon error';
    const err = new Error(message);
    err.daemonError = true;
    throw err;
  }
  return response.result;
}

// ------------------------------------------------------------- HTTP helpers

function sendJson(res, status, obj) {
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json',
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    let data = '';
    req.on('data', (chunk) => { data += chunk; });
    req.on('end', () => resolve(data ? JSON.parse(data) : {}));
    req.on('error', reject);
  });
}

// -------------------------------------------------------------- HTTP server

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, `http://localhost:${PORT}`);

  try {
    // Static files
    if (req.method === 'GET' && (url.pathname === '/' || url.pathname === '/index.html')) {
      res.writeHead(200, { 'Content-Type': 'text/html', 'Cache-Control': 'no-store' });
      return res.end(fs.readFileSync(path.join(UI_DIR, 'index.html')));
    }
    if (req.method === 'GET' && url.pathname === '/app.js') {
      res.writeHead(200, { 'Content-Type': 'application/javascript', 'Cache-Control': 'no-store' });
      return res.end(fs.readFileSync(path.join(UI_DIR, 'app.js')));
    }

    // API: daemon status
    if (req.method === 'GET' && url.pathname === '/api/status') {
      try {
        const status = await ipcCall('daemon.status');
        return sendJson(res, 200, { online: true, ...status });
      } catch (e) {
        return sendJson(res, 200, { online: false, message: e.message });
      }
    }

    // API: incidents list
    if (req.method === 'GET' && url.pathname === '/api/incidents') {
      const incidents = await ipcCall('incidents.list');
      return sendJson(res, 200, { incidents });
    }

    // API: single incident with its events
    const incidentMatch = url.pathname.match(/^\/api\/incidents\/([\w-]+)$/);
    if (req.method === 'GET' && incidentMatch) {
      const data = await ipcCall('incidents.get', { id: incidentMatch[1] });
      return sendJson(res, 200, data);
    }

    // API: event search (log explorer)
    if (req.method === 'GET' && url.pathname === '/api/events') {
      const events = await ipcCall('events.search', {
        query: url.searchParams.get('q') || '',
        limit: parseInt(url.searchParams.get('limit') || '200', 10),
      });
      return sendJson(res, 200, { events });
    }

    // API: start an AI investigation for an incident
    if (req.method === 'POST' && url.pathname === '/api/investigate') {
      const body = await readBody(req);
      if (!body.incident_id) {
        return sendJson(res, 400, { error: 'incident_id is required' });
      }
      const result = await ipcCall('diagnosis.start', { incident_id: body.incident_id });
      history.push({ at: new Date().toISOString(), ...result });
      return sendJson(res, 200, result);
    }

    // API: session investigation history
    if (req.method === 'GET' && url.pathname === '/api/history') {
      return sendJson(res, 200, { history });
    }

    res.writeHead(404, { 'Content-Type': 'text/plain' });
    res.end('not found');
  } catch (e) {
    sendJson(res, 502, { error: e.message });
  }
});

server.listen(PORT, () => {
  console.log(`DevTrace UI running at      http://localhost:${PORT}`);
  console.log(`Daemon IPC socket:          ${SOCKET_PATH}`);
  console.log('Waiting for the daemon to connect…');
});