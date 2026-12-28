import { useState, useEffect, useCallback } from 'react';
import {
  daemonStatus,
  incidentsList,
  incidentsGet,
  eventsSearch,
  diagnosisStart,
  settingsGet,
} from './lib/ipc';
import type {
  IncidentListItem,
  IncidentDetail,
  EventItem,
  DiagnosisResponse,
  Settings,
  DaemonStatus,
} from './types';

type View =
  | 'overview'
  | 'incidents'
  | 'logs'
  | 'investigations'
  | 'resolution'
  | 'settings';

const NAV: { key: View; label: string; icon: string }[] = [
  { key: 'overview', label: 'Overview', icon: '○' },
  { key: 'incidents', label: 'Incidents', icon: '⚑' },
  { key: 'logs', label: 'Log Explorer', icon: '☰' },
  { key: 'investigations', label: 'AI Investigations', icon: '⟡' },
  { key: 'resolution', label: 'Resolution History', icon: '✔' },
  { key: 'settings', label: 'Settings', icon: '⚙' },
];

function StatCard({
  title,
  value,
  subtitle,
  accent,
}: {
  title: string;
  value: string;
  subtitle: string;
  accent: 'blue' | 'red' | 'green' | 'amber' | 'orange' | 'purple';
}) {
  const accentColors: Record<string, string> = {
    blue: 'bg-blue-900/30 text-blue-300 border border-blue-900/40',
    red: 'bg-red-900/30 text-red-300 border border-red-900/40',
    green: 'bg-green-900/30 text-green-300 border border-green-900/40',
    amber: 'bg-amber-900/30 text-amber-300 border border-amber-900/40',
    orange: 'bg-orange-900/30 text-orange-300 border border-orange-900/40',
    purple: 'bg-purple-900/30 text-purple-300 border border-purple-900/40',
  };
  return (
    <div className="panel p-5">
      <div className="text-xs font-semibold text-slate-400 uppercase tracking-wider">
        {title}
      </div>
      <div className="text-2xl font-semibold text-white mt-1">{value}</div>
      <div className="text-xs text-slate-500 mt-1">{subtitle}</div>
      <div className={`mt-3 h-1 w-full rounded-full ${accentColors[accent]}`} />
    </div>
  );
}

function SeverityBadge({ severity }: { severity: string }) {
  const variants: Record<string, string> = {
    critical: 'bg-red-900/30 text-red-300 border border-red-900/40',
    error: 'bg-amber-900/30 text-amber-300 border border-amber-900/40',
    warning: 'bg-orange-900/30 text-orange-300 border border-orange-900/40',
    information: 'bg-blue-900/30 text-blue-300 border border-blue-900/40',
    debug: 'bg-slate-900/30 text-slate-300 border border-slate-900/40',
  };
  return (
    <span className={`badge ${variants[severity as keyof typeof variants]}`}>
      {severity.charAt(0).toUpperCase() + severity.slice(1)}
    </span>
  );
}

function StatusBadge({ status }: { status: string }) {
  const variants: Record<string, string> = {
    open: 'bg-red-900/20 text-red-300 border border-red-900/30',
    investigating:
      'bg-amber-900/20 text-amber-300 border border-amber-900/30',
    resolved:
      'bg-green-900/20 text-green-300 border border-green-900/30',
    dismissed: 'bg-slate-900/20 text-slate-400 border border-slate-800',
  };
  return (
    <span className={`badge ${variants[status as keyof typeof variants]}`}>
      {status.charAt(0).toUpperCase() + status.slice(1)}
    </span>
  );
}

function Overview() {
  const [status, setStatus] = useState<DaemonStatus | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [incidents, setIncidents] = useState<IncidentListItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);

  const refresh = useCallback(async () => {
    setRefreshing(true);
    try {
      const [s, st, inc] = await Promise.all([
        daemonStatus(),
        settingsGet(),
        incidentsList(),
      ]);
      setStatus(s);
      setSettings(st);
      setIncidents(inc);
    } catch {
      // Daemon not reachable — graceful degradation handled below.
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    refresh();
    const interval = setInterval(refresh, 10000);
    return () => clearInterval(interval);
  }, [refresh]);

  const criticalCount = incidents.filter(
    (i) => i.severity === 'critical',
  ).length;
  const errorCount = incidents.filter((i) => i.severity === 'error').length;
  const warningCount = incidents.filter(
    (i) => i.severity === 'warning',
  ).length;

  return (
    <div className="space-y-6">
      <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold text-white tracking-tight">
            Overview
          </h1>
          <p className="text-slate-400 text-sm mt-1">
            Daemon and monitoring status. All values come from the DevTrace
            daemon.
          </p>
        </div>
        <button
          className={`refresh-btn ${refreshing ? 'spinning' : ''}`}
          onClick={refresh}
          title="Refresh"
        >
          <span>↻</span>
        </button>
      </div>

      <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
        <StatCard
          title="Daemon status"
          value={status?.connected ? 'Connected' : 'Disconnected'}
          subtitle={
            status?.connected
              ? 'IPC socket active'
              : 'Start the daemon'
          }
          accent={status?.connected ? 'green' : 'red'}
        />
        <StatCard
          title="Total incidents"
          value={incidents.length.toString()}
          subtitle="Open + resolved"
          accent="blue"
        />
        <StatCard
          title="Critical"
          value={criticalCount.toString()}
          subtitle="Highest severity"
          accent="red"
        />
        <StatCard title="Errors" value={errorCount.toString()} accent="amber" />
        <StatCard title="Warnings" value={warningCount.toString()} accent="orange" />
        <StatCard
          title="Monitoring"
          value={settings?.monitoring_enabled ? 'On' : 'Off'}
          subtitle="Background collection"
          accent="purple"
        />
      </div>

      <div className="panel p-6">
        <h2 className="text-sm font-semibold text-slate-300 mb-4 flex items-center gap-2">
          <span className="w-1.5 h-1.5 rounded-full bg-purple-500"></span>
          Environment
        </h2>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-4 text-sm">
          <div className="bg-white/5 p-3 rounded-lg">
            <div className="text-slate-400 text-xs">Daemon version</div>
            <div className="text-slate-200 mono">
              {status?.version ?? '—'}
            </div>
          </div>
          <div className="bg-white/5 p-3 rounded-lg">
            <div className="text-slate-400 text-xs">IPC socket</div>
            <div className="text-slate-200 mono">
              {status?.connected ? 'connected' : 'unavailable'}
            </div>
          </div>
          <div className="bg-white/5 p-3 rounded-lg">
            <div className="text-slate-400 text-xs">Monitoring</div>
            <div className="text-slate-200 mono">
              {settings?.monitoring_enabled ? 'enabled' : 'disabled'}
            </div>
          </div>
          <div className="bg-white/5 p-3 rounded-lg">
            <div className="text-slate-400 text-xs">AI provider</div>
            <div className="text-slate-200 mono">
              groq (offline-safe)
            </div>
          </div>
        </div>
      </div>

      {loading ? (
        <div className="panel p-12 text-center text-slate-400">
          Loading from daemon…
        </div>
      ) : (
        <div className="panel p-6">
          <h2 className="text-sm font-semibold text-slate-300 mb-4">
            Recent incidents
          </h2>
          {incidents.length === 0 ? (
            <div className="text-center py-8 text-slate-500">
              No incidents detected yet. Start the daemon to begin monitoring.
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-sm">
                <thead>
                  <tr className="border-b border-white/10">
                    <th className="table-header text-left pb-2">Title</th>
                    <th className="table-header text-left pb-2">Severity</th>
                    <th className="table-header text-left pb-2">Status</th>
                    <th className="table-header text-right pb-2">Events</th>
                  </tr>
                </thead>
                <tbody>
                  {incidents.slice(0, 8).map((inc) => (
                    <tr
                      key={inc.id}
                      className="border-b border-white/5 last:border-0"
                    >
                      <td className="py-3 text-slate-200">{inc.title}</td>
                      <td className="py-3">
                        <SeverityBadge severity={inc.severity} />
                      </td>
                      <td className="py-3">
                        <StatusBadge status={inc.status} />
                      </td>
                      <td className="py-3 text-right text-slate-400 mono">
                        {inc.event_count}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

function IncidentsExplorer() {
  const [incidents, setIncidents] = useState<IncidentListItem[]>([]);
  const [query, setQuery] = useState('');
  const [sevFilter, setSevFilter] = useState('all');
  const [statusFilter, setStatusFilter] = useState('all');
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    loadIncidents();
  }, []);

  const loadIncidents = useCallback(async () => {
    setRefreshing(true);
    try {
      const inc = await incidentsList();
      setIncidents(inc);
    } catch {
      // Daemon not reachable
    } finally {
      setRefreshing(false);
    }
  }, []);

  const refresh = useCallback(async () => {
    setRefreshing(true);
    try {
      const inc = await incidentsList();
      setIncidents(inc);
    } catch {
      // Daemon not reachable
    } finally {
      setRefreshing(false);
    }
  }, []);

  const filtered = incidents.filter((inc) => {
    const matchQuery =
      inc.title.toLowerCase().includes(query.toLowerCase()) ||
      (inc.application ?? '').toLowerCase().includes(query.toLowerCase()) ||
      (inc.service ?? '').toLowerCase().includes(query.toLowerCase());
    const matchSev = sevFilter === 'all' || inc.severity === sevFilter;
    const matchStatus =
      statusFilter === 'all' || inc.status === statusFilter;
    return matchQuery && matchSev && matchStatus;
  });

  const selectIncident = (id: string) => {
    // Navigate to investigations and pre-select
    // The investigations view reads from selectedIncident via context/state
    // For now we just mark it
  };

  return (
    <div className="space-y-6">
      <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold text-white tracking-tight">
            Incidents
          </h1>
          <p className="text-slate-400 text-sm mt-1">
            Grouped error events detected by the engine. Data comes from the
            daemon.
          </p>
        </div>
        <div className="flex gap-2">
          <input
            className="input w-64"
            placeholder="Search title, application, service…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <button
            className={`refresh-btn ${refreshing ? 'spinning' : ''}`}
            onClick={refresh}
            title="Refresh incidents"
          >
            <span>↻</span>
          </button>
        </div>
      </div>

      <div className="flex gap-2">
        <button
          className={`btn-outline ${
            sevFilter === 'all' ? 'bg-purple-600/20 text-white border-purple-500' : ''
          }`}
          onClick={() => setSevFilter('all')}
        >
          All severity
        </button>
        {['critical', 'error', 'warning', 'information', 'debug'].map((s) => (
          <button
            key={s}
            className={`btn-outline ${
              sevFilter === s ? 'bg-purple-600/20 text-white border-purple-500' : ''
            }`}
            onClick={() => setSevFilter(s)}
          >
            {s.charAt(0).toUpperCase() + s.slice(1)}
          </button>
        ))}
        <button
          className={`btn-outline ${
            statusFilter === 'all' ? 'bg-purple-600/20 text-white border-purple-500' : ''
          }`}
          onClick={() => setStatusFilter('all')}
        >
          All status
        </button>
        {['open', 'investigating', 'resolved', 'dismissed'].map((s) => (
          <button
            key={s}
            className={`btn-outline ${
              statusFilter === s ? 'bg-purple-600/20 text-white border-purple-500' : ''
            }`}
            onClick={() => setStatusFilter(s)}
          >
            {s.charAt(0).toUpperCase() + s.slice(1)}
          </button>
        ))}
      </div>

      <div className="panel p-0 overflow-hidden">
        <div className="overflow-x-auto border-b border-white/10">
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b border-white/10 bg-white/5">
                <th className="table-header text-left pb-3 pl-6">Title</th>
                <th className="table-header text-left pb-3 pl-4">Application</th>
                <th className="table-header text-left pb-3 pl-4">Service</th>
                <th className="table-header text-left pb-3 pl-4">First observed</th>
                <th className="table-header text-left pb-3 pl-4">Last observed</th>
                <th className="table-header text-center pb-3">Events</th>
                <th className="table-header text-center pb-3">Severity</th>
                <th className="table-header text-center pb-3">Status</th>
                <th className="table-header text-center pb-3">Action</th>
              </tr>
            </thead>
            <tbody>
              {filtered.length === 0 ? (
                <tr>
                  <td colSpan={9} className="py-8 text-center text-slate-500">
                    No incidents match your filters.
                  </td>
                </tr>
              ) : (
                filtered.map((inc) => (
                  <tr
                    key={inc.id}
                    className="border-b border-white/5 hover:bg-white/3 transition-colors cursor-pointer group"
                    onClick={() => {
                      // Store selected incident for investigations
                      window.dispatchEvent(
                        new CustomEvent('devtrace-select-incident', {
                          detail: { id: inc.id },
                        }),
                      );
                    }}
                  >
                    <td className="py-4 pl-6 text-slate-200">{inc.title}</td>
                    <td className="py-4 pl-4 text-slate-400 mono">
                      {inc.application ?? '—'}
                    </td>
                    <td className="py-4 pl-4 text-slate-400 mono">
                      {inc.service ?? '—'}
                    </td>
                    <td className="py-4 pl-4 text-slate-400 mono">
                      {inc.first_seen}
                    </td>
                    <td className="py-4 pl-4 text-slate-400 mono">
                      {inc.last_seen}
                    </td>
                    <td className="py-4 text-center text-slate-400 mono">
                      {inc.event_count}
                    </td>
                    <td className="py-4 text-center">
                      <SeverityBadge severity={inc.severity} />
                    </td>
                    <td className="py-4 text-center">
                      <StatusBadge status={inc.status} />
                    </td>
                    <td className="py-4 text-center">
                      <button
                        className="btn btn-outline btn-sm"
                        onClick={(e) => {
                          e.stopPropagation();
                          window.dispatchEvent(
                            new CustomEvent('devtrace-select-incident', {
                              detail: { id: inc.id },
                            }),
                          );
                        }}
                      >
                        Investigate
                      </button>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}

function LogExplorer() {
  const [events, setEvents] = useState<EventItem[]>([]);
  const [query, setQuery] = useState('');
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    loadEvents();
  }, []);

  const loadEvents = useCallback(async () => {
    setRefreshing(true);
    try {
      const ev = await eventsSearch(query, 200);
      setEvents(ev);
    } catch {
      // Daemon not reachable
    } finally {
      setRefreshing(false);
    }
  }, [query]);

  const refresh = useCallback(async () => {
    setRefreshing(true);
    try {
      const ev = await eventsSearch(query, 200);
      setEvents(ev);
    } catch {
      // Daemon not reachable
    } finally {
      setRefreshing(false);
    }
  }, [query]);

  return (
    <div className="space-y-6">
      <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold text-white tracking-tight">
            Log Explorer
          </h1>
          <p className="text-slate-400 text-sm mt-1">
            Searchable view of collected events from the daemon.
          </p>
        </div>
        <div className="flex gap-2">
          <input
            className="input w-64"
            placeholder="Search messages…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') refresh();
            }}
          />
          <button
            className={`refresh-btn ${refreshing ? 'spinning' : ''}`}
            onClick={refresh}
            title="Refresh logs"
          >
            <span>↻</span>
          </button>
        </div>
      </div>

      <div className="bg-charcoal-900 rounded-lg border border-white/10 p-4 overflow-x-auto mono text-xs">
        {events.length === 0 ? (
          <div className="text-slate-500">
            No events collected yet. Start the daemon to begin ingestion.
          </div>
        ) : (
          events.map((ev) => (
            <div
              key={ev.id}
              className="border-b border-white/5 last:border-0 py-2"
            >
              <div className="text-slate-500 text-xs mr-4">{ev.timestamp}</div>
              <span className="text-slate-400 text-xs">{ev.priority}</span>
              <div className="text-slate-200 text-xs">{ev.original_message}</div>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

function copyToClipboard(text: string, btn: HTMLButtonElement) {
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

function Investigations() {
  const [selectedIncidentId, setSelectedIncidentId] = useState<string | null>(
    null,
  );
  const [diagnosis, setDiagnosis] = useState<DiagnosisResponse | null>(null);
  const [incidents, setIncidents] = useState<IncidentListItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    // Load incidents for the dropdown
    incidentsList().then(setIncidents).catch(() => {});

    // Listen for incident selection from the Incidents tab
    const handler = (event: CustomEvent) => {
      setSelectedIncidentId(event.detail.id);
    };
    window.addEventListener('devtrace-select-incident', handler);
    return () => window.removeEventListener('devtrace-select-incident', handler);
  }, []);

  const selectedIncident = incidents.find((i) => i.id === selectedIncidentId);

  const startInvestigation = async () => {
    if (!selectedIncidentId) return;
    setLoading(true);
    setError(null);
    setDiagnosis(null);
    try {
      const d = await diagnosisStart(selectedIncidentId);
      setDiagnosis(d);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Investigation failed');
    } finally {
      setLoading(false);
    }
  };

  const oneLineFix =
    diagnosis?.solutions &&
    diagnosis.solutions.length > 0
      ? diagnosis.solutions.join(' ; ')
      : '';

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-2xl font-semibold text-white tracking-tight">
          AI Investigations
        </h1>
        <p className="text-slate-400 text-sm mt-1">
          Investigate incidents using Groq with local context preprocessing and
          redaction. The AI receives only a redacted, locally-prepared context —
          never your raw logs or API key.
        </p>
      </div>

      <div className="panel p-6">
        <div className="max-w-3xl">
          {error && (
            <div className="text-red-300 text-sm mb-4 p-3 bg-red-900/10 border border-red-900/20 rounded-lg">
              {error}
            </div>
          )}
          <div className="input-group mb-6">
            <label>Select incident to investigate</label>
            <select
              className="input"
              value={selectedIncidentId ?? ''}
              onChange={(e) => setSelectedIncidentId(e.target.value || null)}
              disabled={loading}
            >
              <option value="">Select an incident…</option>
              {incidents.map((inc) => (
                <option key={inc.id} value={inc.id}>
                  {inc.title} ({inc.severity})
                </option>
              ))}
            </select>
          </div>
          {selectedIncident && (
            <div className="bg-white/5 p-3 rounded-lg mb-4">
              <div className="text-slate-400 text-xs">Selected incident</div>
              <div className="text-slate-200 mono text-sm">
                {selectedIncident.title}
              </div>
              <div className="text-slate-500 text-xs mt-1">
                {selectedIncident.event_count} event(s) · {selectedIncident.severity}
              </div>
            </div>
          )}
          <button
            className={`btn btn-primary w-full ${loading ? 'opacity-50' : ''}`}
            onClick={startInvestigation}
            disabled={loading || !selectedIncidentId}
          >
            {loading ? (
              <>
                <span className="spinner"></span> Investigating with Groq…
              </>
            ) : (
              'Start AI Investigation'
            )}
          </button>
        </div>
      </div>

      {diagnosis && (
        <div className="panel p-6">
          <h2 className="text-sm font-semibold text-slate-300 mb-4">
            Diagnosis Results
          </h2>
          <div className="result-block">
            <h3>Root cause</h3>
            <p>{diagnosis.root_cause}</p>
          </div>
          <div className="result-block">
            <h3>Summary</h3>
            <p>{diagnosis.summary}</p>
          </div>
          <div className="result-block">
            <h3>Confidence</h3>
            <p>
              {Math.round((diagnosis.confidence || 0) * 100)}%
            </p>
            <div className="confidence-bar">
              <div
                className="confidence-fill"
                style={{ width: `${Math.round(diagnosis.confidence * 100)}%` }}
              />
            </div>
          </div>
          <div className="result-block">
            <h3>Evidence</h3>
            {diagnosis.evidence.length > 0 ? (
              <ul>
                {diagnosis.evidence.map((e, i) => (
                  <li key={i}>{e}</li>
                ))}
              </ul>
            ) : (
              <p className="text-slate-500">— none provided —</p>
            )}
          </div>
          <div className="result-block">
            <h3>Suggested solutions</h3>
            {diagnosis.solutions.length > 0 ? (
              <ul>
                {diagnosis.solutions.map((s, i) => (
                  <li key={i}>{s}</li>
                ))}
              </ul>
            ) : (
              <p className="text-slate-500">— none provided —</p>
            )}
          </div>
          <div className="result-block">
            <h3>How to verify</h3>
            {diagnosis.verification_steps.length > 0 ? (
              <ul>
                {diagnosis.verification_steps.map((s, i) => (
                  <li key={i}>{s}</li>
                ))}
              </ul>
            ) : (
              <p className="text-slate-500">— none provided —</p>
            )}
          </div>
          <div className="oneline-fix">
            <h3>
              One-line fix
              <button
                className="copy-btn"
                onClick={(e) => {
                  e.stopPropagation();
                  copyToClipboard(oneLineFix, e.currentTarget);
                }}
              >
                Copy
              </button>
            </h3>
            <div className="fix-text">{oneLineFix}</div>
          </div>
        </div>
      )}
    </div>
  );
}

function ResolutionHistory() {
  const [refreshing, setRefreshing] = useState(false);

  const refresh = useCallback(async () => {
    setRefreshing(true);
    setRefreshing(false);
  }, []);

  return (
    <div className="space-y-6">
      <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold text-white tracking-tight">
            Resolution History
          </h1>
          <p className="text-slate-400 text-sm mt-1">
            Previous diagnoses, approved actions, and verification outcomes.
          </p>
        </div>
        <button
          className={`btn-outline ${refreshing ? 'spinning' : ''}`}
          onClick={refresh}
          title="Refresh history"
        >
          <span>↻</span>
        </button>
      </div>
      <div className="panel p-6">
        <div className="text-center py-12 text-slate-500">
          No resolution history yet. Approved fixes appear here after execution.
        </div>
      </div>
    </div>
  );
}

function Settings() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    settingsGet().then(setSettings).finally(() => setLoading(false));
  }, []);

  const refresh = useCallback(async () => {
    setRefreshing(true);
    try {
      const s = await settingsGet();
      setSettings(s);
    } catch {
      // Daemon not reachable
    } finally {
      setRefreshing(false);
    }
  }, []);

  return (
    <div className="space-y-6">
      <div className="flex flex-col md:flex-row md:items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold text-white tracking-tight">
            Settings
          </h1>
          <p className="text-slate-400 text-sm mt-1">
            Monitoring, AI, privacy, and retention controls.
          </p>
        </div>
        <button
          className={`btn-outline ${refreshing ? 'spinning' : ''}`}
          onClick={refresh}
          title="Refresh settings"
        >
          <span>↻</span>
        </button>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
        <div className="panel p-6 space-y-5">
          <h2 className="text-sm font-semibold text-slate-300">Monitoring</h2>
          <label className="flex items-center gap-3 cursor-pointer">
            <input
              type="checkbox"
              className="rounded border-white/20 bg-white/5 focus:ring-purple-500"
              defaultChecked={settings?.monitoring_enabled}
              onChange={() => {
                // TODO: wire settings update via daemon IPC
              }}
            />
            <span className="text-sm text-slate-200">
              Enable background monitoring
            </span>
          </label>
          <label className="flex items-center gap-3 cursor-pointer">
            <input
              type="checkbox"
              className="rounded border-white/20 bg-white/5 focus:ring-purple-500"
              defaultChecked
              onChange={() => {
                // TODO: wire settings update via daemon IPC
              }}
            />
            <span className="text-sm text-slate-200">
              Collect system journal
            </span>
          </label>
          <label className="flex items-center gap-3 cursor-pointer">
            <input
              type="checkbox"
              className="rounded border-white/20 bg-white/5 focus:ring-purple-500"
              defaultChecked
              onChange={() => {
                // TODO: wire settings update via daemon IPC
              }}
            />
            <span className="text-sm text-slate-200">
              Collect pacman transactions
            </span>
          </label>
        </div>
        <div className="panel p-6 space-y-5">
          <h2 className="text-sm font-semibold text-slate-300">AI provider</h2>
          <p className="text-xs text-slate-500">
            Groq API key is stored securely and never sent to the frontend.
          </p>
          <input className="input" type="password" placeholder="Groq API key" />
          <button className="btn btn-outline w-full">Save API key</button>
        </div>
        <div className="panel p-6">
          <h2 className="text-sm font-semibold text-slate-300 mb-4">
            Data retention
          </h2>
          <p className="text-xs text-slate-500 mb-3">
            Events older than the retention period are pruned automatically.
          </p>
          <div className="flex items-center gap-3">
            <input
              className="input w-24"
              type="number"
              defaultValue={settings?.retention_days ?? 30}
            />
            <span className="text-sm text-slate-400">days</span>
          </div>
        </div>
      </div>
    </div>
  );
}

export default function App() {
  const [view, setView] = useState<View>('overview');

  return (
    <div className="min-h-screen bg-charcoal-950 text-slate-200">
      <aside className="fixed left-0 top-0 h-full w-16 bg-charcoal-900 border-r border-white/10 z-20 flex flex-col items-center pt-8 pb-4 gap-1">
        {NAV.map((n) => {
          const active = view === n.key;
          return (
            <button
              key={n.key}
              onClick={() => setView(n.key)}
              className={`w-8 h-8 rounded-lg flex items-center justify-center transition-colors ${
                active
                  ? 'bg-purple-600/20 text-white border border-purple-500/50 shadow'
                  : 'text-slate-500 hover:text-white hover:bg-white/5'
              }`}
              title={n.label}
            >
              {n.icon}
            </button>
          );
        })}
      </aside>

      <div className="ml-16 p-8 md:p-12 max-w-7xl mx-auto w-full">
        {view === 'overview' && <Overview />}
        {view === 'incidents' && <IncidentsExplorer />}
        {view === 'logs' && <LogExplorer />}
        {view === 'investigations' && <Investigations />}
        {view === 'resolution' && <ResolutionHistory />}
        {view === 'settings' && <Settings />}
      </div>
    </div>
  );
}