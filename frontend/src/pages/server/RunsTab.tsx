import { RefreshCw } from "lucide-react";
import { api } from "../../api/client";
import { useAsync } from "../../lib/useAsync";
import { EmptyState, ErrorBox, Section, Spinner } from "../../components/ui";
import { RunsTable } from "../../components/RunsTable";
import type { TabProps } from "./ServerDetailPage";

export function RunsTab({ serverId, limit = 50, compact }: TabProps & { limit?: number; compact?: boolean }) {
  const res = useAsync(() => api.listRuns({ server_id: serverId, limit }), [serverId, limit], { refreshMs: 15_000 });
  const body = (
    <>
      {res.loading && <Spinner />}
      {res.error && <ErrorBox error={res.error} onRetry={() => void res.reload()} />}
      {res.data && res.data.length === 0 && <EmptyState title="No task runs yet" />}
      {res.data && res.data.length > 0 && <RunsTable runs={res.data} showServer={false} />}
    </>
  );
  if (compact) return body;
  return (
    <Section
      title={`Recent task runs (last ${limit})`}
      actions={
        <button className="btn-ghost p-1" onClick={() => void res.reload()} title="Refresh">
          <RefreshCw className={`size-4 ${res.refreshing ? "animate-spin" : ""}`} />
        </button>
      }
    >
      {body}
    </Section>
  );
}
