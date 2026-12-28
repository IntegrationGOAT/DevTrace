export interface Incident {
  id: string;
  title: string;
  severity: 'critical' | 'error' | 'warning' | 'information' | 'debug';
  status: 'open' | 'investigating' | 'resolved' | 'dismissed';
  fingerprint: string;
  first_seen: string;
  last_seen: string;
  event_count: number;
  application?: string | null;
  service?: string | null;
}

export interface IncidentListItem {
  id: string;
  title: string;
  severity: string;
  status: string;
  event_count: number;
  application?: string | null;
  service?: string | null;
  first_seen: string;
  last_seen: string;
}

export interface IncidentDetail {
  incident: IncidentListItem;
  events: EventItem[];
}

export interface EventItem {
  id: string;
  source: string;
  timestamp: string;
  priority: string;
  application?: string | null;
  service?: string | null;
  pid?: number | null;
  original_message: string;
  normalized_message: string;
  fingerprint: string;
}

export interface Diagnosis {
  id: string;
  incident_id: string;
  root_cause: string;
  confidence: number;
  evidence: string[];
  explanation: string;
  created_at: string;
  event_ids: string[];
}

export interface DiagnosisResponse {
  root_cause: string;
  summary: string;
  confidence: number;
  severity: string;
  evidence: string[];
  solutions: string[];
  required_info: string[];
  verification_steps: string[];
}

export interface FixProposal {
  id: string;
  diagnosis_id: string;
  description: string;
  commands: string[];
  explanation: string;
  risk_level: 'read_only' | 'low' | 'medium' | 'high';
  preconditions: string[];
  expected_result: string;
  verification: string;
  approval_status: 'pending' | 'approved' | 'rejected' | 'executed' | 'failed' | 'verified';
}

export interface DaemonStatus {
  connected: boolean;
  version: string;
}

export interface Settings {
  monitoring_enabled: boolean;
  retention_days: number;
}