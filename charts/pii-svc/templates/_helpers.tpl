{{/* Chart name (overridable). */}}
{{- define "pii-svc.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/* Fully-qualified release name. */}}
{{- define "pii-svc.fullname" -}}
{{- if .Values.fullnameOverride }}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" }}
{{- else }}
{{- $name := default .Chart.Name .Values.nameOverride }}
{{- if contains $name .Release.Name }}
{{- .Release.Name | trunc 63 | trimSuffix "-" }}
{{- else }}
{{- printf "%s-%s" .Release.Name $name | trunc 63 | trimSuffix "-" }}
{{- end }}
{{- end }}
{{- end }}

{{/* Chart label (name-version). */}}
{{- define "pii-svc.chart" -}}
{{- printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/* Common labels. */}}
{{- define "pii-svc.labels" -}}
helm.sh/chart: {{ include "pii-svc.chart" . }}
{{ include "pii-svc.selectorLabels" . }}
{{- if .Chart.AppVersion }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
{{- end }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
app.kubernetes.io/part-of: pii-svc
{{- end }}

{{/* Selector labels. */}}
{{- define "pii-svc.selectorLabels" -}}
app.kubernetes.io/name: {{ include "pii-svc.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{/* ServiceAccount name. */}}
{{- define "pii-svc.serviceAccountName" -}}
{{- if .Values.serviceAccount.create }}
{{- default (include "pii-svc.fullname" .) .Values.serviceAccount.name }}
{{- else }}
{{- default "default" .Values.serviceAccount.name }}
{{- end }}
{{- end }}

{{/* Secret name (existing or chart-managed). */}}
{{- define "pii-svc.secretName" -}}
{{- if .Values.existingSecret }}{{ .Values.existingSecret }}{{- else }}{{ include "pii-svc.fullname" . }}{{- end }}
{{- end }}

{{/* True when a Secret is in play (chart-managed or existing). */}}
{{- define "pii-svc.hasSecret" -}}
{{- if or .Values.existingSecret .Values.auth.token .Values.hfToken }}true{{- end }}
{{- end }}

{{/* Fully-qualified image ref. */}}
{{- define "pii-svc.image" -}}
{{- $tag := .Values.image.tag | default .Chart.AppVersion -}}
{{- printf "%s:%s" .Values.image.repository $tag -}}
{{- end }}
