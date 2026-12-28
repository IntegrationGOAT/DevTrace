// DevTrace UI logic. Talks only to this origin's /api endpoints, which the
// Node server bridges to the daemon's Unix domain socket IPC.

'use strict';

const $ = (id) => document.getElementById(id);

// ------------------------------------------------------------------ state

let incidents = [];
let selectedIncident = null;
let logsLoaded = false;

// --------------------------------------------------------------- utilities

function escapeHtml(str) {
  const map = {
    '&': '&' + 'amp;',
    '<': '&' + 'lt;',
    '>': '&' + 'gt;',
    '"': '&' + 'quot;',
    "'": '&' + '#39;',
  };
  return String(str ?? '').replace(/[&<>"']/g, (ch) => map[ch]);
}

async function api(path, options) {
  const response = await fetch(path, { cache: 'no-store', ...options });
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data.error || `request failed (${response.status})`);
  return data;
}

function severityBadge(sev) {
  const s = String(sev || '').toLowerCase();
  return `<span class="badge ${escapeHtml(s)}">${escapeHtml(s)}</span>`;
}

function formatTime(ts) {
  if (!ts) return '';
  try { return new Date(ts).toLocaleString(); } catch { return ts; }
}

// ------------------------------------------------------------- navigation

document.querySelectorAll('.nav-btn').forEach((btn) => {
  btn.addEventListener('click', () => {
    document.querySelectorAll('.nav-btn').forEach((b) => b.classList.remove('active'));
    btn.classList.add('active');
    const section = btn.dataset.section;
    document.querySelectorAll('.main > section').forEach((s) => s.classList.add('hidden'));
    $(`section-${section}`).classList.remove('hidden');

    if (section === 'logs' && !logsLoaded) {
      logsLoaded = true;
      loadLogs();
    }
    if (section === 'history') loadHistory();
    if (section === 'ai') renderAiSelected();
  });
});

// ------------------------------------------------------------------- overview

async function refreshOverview() {
  try {
    const [status, data] = await Promise.all([api('/api/status'), api('/api/incidents')]);
    const bar = $('statusbar');
    if (status.online) {
      bar.classList.add('online');
      $('statusbar-text').textContent =
        `Connected · v${status.version} · up ${Math.round((status.uptime_secs || 0) / 60)} min`;
      $('stat-monitoring').textContent = status.monitoring ? 'On' : 'Off';
      $('stat-monitoring-card').classList.toggle('on', !!status.monitoring);
    } else {
      bar.classList.remove('online');
      $('statusbar-text').textContent = 'Daemon offline — start devtrace-daemon';
      $('stat-monitoring').textContent = 'Off';
    }

    const counts = { critical: 0, error: 0, warning: 0 };
    for (const inc of data.incidents || []) {
      const sev = String(inc.severity || '').toLowerCase();
      if (counts[sev] !== undefined) counts[sev] += 1;
    }
    $('stat-critical').textContent = counts.critical;
    $('stat-error').textContent = counts.error;
    $('stat-warning').textContent = counts.warning;

    if (status.online) {
      $('env-info').innerHTML =
        `Daemon <b>v${escapeHtml(status.version)}</b> · monitoring ` +
        `<b>${status.monitoring ? 'enabled' : 'disabled'}</b> · ` +
        `${(data.incidents || []).length} incident group(s) tracked`;
    }
  } catch {
    $('statusbar').classList.remove('online');
    $('statusbar-text').textContent = 'UI server unreachable';
    $('stat-monitoring').textContent = 'Off';
  }
}

// -------------------------------------------------------------- incidents

async function loadIncidents() {
  const container = $('incident-list');
  try {
    const data = await api('/api/incidents');
    incidents = data.incidents || [];
  } catch (e) {
    container.innerHTML = `<div class="error-note">${escapeHtml(e.message)}</div>`;
    return;
  }
  renderIncidents();
}

function renderIncidents() {
  const container = $('incident-list');
  const query = $('incident-search').value.trim().toLowerCase();
  const severity = $('incident-severity').value;

  const filtered = incidents.filter((inc) => {
    const matchesQuery =
      !query ||
      inc.title.toLowerCase().includes(query) ||
      (inc.application || '').toLowerCase().includes(query) ||
      (inc.service || '').toLowerCase().includes(query);
    const matchesSeverity = severity === 'all' || String(inc.severity || '').toLowerCase() === severity;
    return matchesQuery && matchesSeverity;
  });

  if (filtered.length === 0) {
    container.innerHTML =
      '<div class="empty">No incidents match. The daemon only groups warning-and-worse events.</div>';
    return;
  }

  container.innerHTML = filtered
    .map(
      (inc) => `
      <div class="incident ${selectedIncident && selectedIncident.id === inc.id ? 'selected' : ''}" data-id="${inc.id}">
        <div class="row">
          <span class="title">${escapeHtml(inc.title)}</span>
          ${severityBadge(inc.severity)}
        </div>
        <div class="meta">
          <span>first seen ${escapeHtml(formatTime(inc.first_seen))}</span>
          <span>last seen ${escapeHtml(formatTime(inc.last_seen))}</span>
          <span>${inc.event_count} event(s)</span>
          <span>${escapeHtml(inc.service || inc.application || inc.fingerprint.slice(0, 12))}</span>
        </div>
      </div>`
    )
    .join('');

  container.querySelectorAll('.incident').forEach((el) => {
    el.addEventListener('click', () => {
      const id = el.dataset.id;
      selectedIncident = incidents.find((i) => i.id === id) || null;
      container.querySelectorAll('.incident').forEach((c) => c.classList.remove('selected'));
      el.classList.add('selected');
      renderAiSelected();
      document.querySelector('.nav-btn[data-section="ai"]').click();
    });
  });
}

$('incident-search').addEventListener('input', renderIncidents);
$('incident-severity').addEventListener('change', renderIncidents);

// ------------------------------------------------------------- log explorer

async function loadLogs() {
  const container = $('log-list');
  try {
    const q = encodeURIComponent($('log-search').value.trim());
    const data = await api(`/api/events?q=${q}&limit=200`);
    const events = data.events || [];
    if (events.length === 0) {
      container.innerHTML = '<div class="empty">No events collected yet.</div>';
      return;
    }
    container.innerHTML = events
      .map(
        (ev) => `
        <div class="logline">
          <span class="time">${escapeHtml(formatTime(ev.timestamp))}</span>
          <span class="sev ${escapeHtml(ev.priority)}">${escapeHtml(ev.priority)}</span>
          <span>${escapeHtml(ev.original_message || ev.normalized_message)}</span>
        </div>`
      )
      .join('');
  } catch (e) {
    container.innerHTML = `<div class="error-note">${escapeHtml(e.message)}</div>`;
  }
}

$('log-refresh').addEventListener('click', loadLogs);
$('log-search').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') loadLogs();
});

// ------------------------------------------------------------ AI workflow

function renderAiSelected() {
  const box = $('ai-selected');
  const runBtn = $('ai-run');
  if (!selectedIncident) {
    box.innerHTML = '<div class="empty">Pick an incident on the Incidents tab first.</div>';
    runBtn.disabled = true;
    return;
  }
  box.innerHTML = `
    <div class="row" style="display:flex;justify-content:space-between;gap:10px;align-items:baseline">
      <span class="title">${escapeHtml(selectedIncident.title)}</span>
      ${severityBadge(selectedIncident.severity)}
    </div>
    <div class="meta" style="color:var(--muted);font-size:0.75rem;margin-top:6px">
      ${selectedIncident.event_count} event(s) · last seen ${escapeHtml(formatTime(selectedIncident.last_seen))}
    </div>`;
  runBtn.disabled = false;
}

function copyToClipboard(text, btn) {
  navigator.clipboard.writeText(text).then(() => {
    const orig = btn.textContent;
    btn.textContent = 'Copied!';
    btn.classList.add('copied');
    setTimeout(() => {
      btn.textContent = orig;
      btn.classList.remove('copied');
    }, 1200);
  });
}

$('ai-run').addEventListener('click', async () => {
  if (!selectedIncident) return;
  const runBtn = $('ai-run');
  const errorBox = $('ai-error');
  const resultPanel = $('ai-result-panel');
  const resultBox = $('ai-result');

  errorBox.classList.add('hidden');
  resultPanel.classList.add('hidden');
  runBtn.disabled = true;
  runBtn.innerHTML = '<span class="spinner"></span>Investigating with Groq…';

  try {
    const result = await api('/api/investigate', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ incident_id: selectedIncident.id }),
    });
    const d = result.diagnosis || {};
    const confidencePct = Math.round((d.confidence || 0) * 100);
    const list = (items) =>
      items && items.length
        ? `<ul>${items.map((i) => `<li>${escapeHtml(i)}</li>`).join('')}</ul>`
        : '<p style="color:var(--muted)">— none provided —</p>';

    // Build one-line fix: all solution commands joined into a single line.
    const oneLineFix = (d.solutions && d.solutions.length)
      ? d.solutions.map((s) => escapeHtml(s)).join(' ; ')
      : '';

    resultBox.innerHTML = `
      <div class="result-block"><h3>Root cause</h3><p>${escapeHtml(d.root_cause)}</p></div>
      <div class="result-block"><h3>Summary</h3><p>${escapeHtml(d.summary)}</p></div>
      <div class="result-block"><h3>Confidence · ${confidencePct}%</h3>
        <div class="confidence-bar"><div class="confidence-fill" style="width:${confidencePct}%"></div></div>
      </div>
      <div class="result-block"><h3>Evidence</h3>${list(d.evidence)}</div>
      <div class="result-block"><h3>Suggested solutions</h3>${list(d.solutions)}</div>
      <div class="result-block"><h3>How to verify</h3>${list(d.verification_steps)}</div>
      <div class="oneline-fix">
        <h3>
          One-line fix
          <button class="copy-btn" id="copy-oneline">Copy</button>
        </h3>
        <div class="fix-text">${oneLineFix}</div>
      </div>`;

    resultPanel.classList.remove('hidden');

    // Wire up copy button
    document.getElementById('copy-oneline').addEventListener('click', () => {
      copyToClipboard(oneLineFix, document.getElementById('copy-oneline'));
    });

  } catch (e) {
    errorBox.textContent = e.message;
    errorBox.classList.remove('hidden');
  } finally {
    runBtn.disabled = false;
    runBtn.textContent = 'Start AI Investigation';
  }
});

// ---------------------------------------------------------------- history

async function loadHistory() {
  const container = $('history-list');
  try {
    const data = await api('/api/history');
    const items = data.history || [];
    if (items.length === 0) {
      container.innerHTML = '<div class="empty">No investigations yet this session.</div>';
      return;
    }
    container.innerHTML = items
      .map(
        (h) => `
        <div class="panel" style="margin-bottom:10px">
          <div class="row" style="display:flex;justify-content:space-between;gap:10px;align-items:baseline">
            <span class="title">${escapeHtml(h.incident ? h.incident.title : 'unknown')}</span>
            <span style="color:var(--muted);font-size:0.72rem">${escapeHtml(formatTime(h.at))}</span>
          </div>
          <p style="font-size:0.85rem;margin-top:8px">${escapeHtml(h.diagnosis ? h.diagnosis.root_cause : '')}</p>
        </div>`
      )
      .join('');
  } catch (e) {
    container.innerHTML = `<div class="error-note">${escapeHtml(e.message)}</div>`;
  }
}

// ------------------------------------------------------------------- boot

refreshOverview();
loadIncidents();
setInterval(refreshOverview, 10000);

// --- refresh button wiring ---
$('refresh-overview').addEventListener('click', async (e) => {
  e.currentTarget.classList.add('spinning');
  await refreshOverview();
  e.currentTarget.classList.remove('spinning');
});
$('refresh-incidents').addEventListener('click', async (e) => {
  e.currentTarget.classList.add('spinning');
  await loadIncidents();
  e.currentTarget.classList.remove('spinning');
});
$('refresh-logs').addEventListener('click', loadLogs);
$('refresh-history').addEventListener('click', loadHistory);
$('refresh-env').addEventListener('click', refreshOverview);
