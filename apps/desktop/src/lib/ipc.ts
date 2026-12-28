import { invoke } from '@tauri-apps/api/core';
import type {
  DaemonStatus,
  IncidentListItem,
  IncidentDetail,
  EventItem,
  DiagnosisResponse,
  Settings,
} from '../types';

export async function daemonStatus(): Promise<DaemonStatus> {
  return invoke<DaemonStatus>('daemon_status');
}

export async function incidentsList(): Promise<IncidentListItem[]> {
  return invoke<IncidentListItem[]>('incidents_list');
}

export async function incidentsGet(id: string): Promise<IncidentDetail> {
  return invoke<IncidentDetail>('incidents_get', { id });
}

export async function eventsSearch(
  query?: string,
  limit = 200,
): Promise<EventItem[]> {
  return invoke<EventItem[]>('events_search', { query, limit });
}

export async function diagnosisStart(
  incidentId: string,
): Promise<DiagnosisResponse> {
  return invoke<DiagnosisResponse>('diagnosis_start', { incident_id: incidentId });
}

export async function settingsGet(): Promise<Settings> {
  return invoke<Settings>('settings_get');
}

export async function settingsUpdate(
  monitoringEnabled?: boolean,
  retentionDays?: number,
): Promise<Settings> {
  return invoke<Settings>('settings_update', {
    monitoring_enabled: monitoringEnabled,
    retention_days: retentionDays,
  });
}