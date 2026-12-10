import React from 'react';
import {AlertTriangle,CheckCircle2} from 'lucide-react';
import {needsAttention} from './resourceListModel.js';
export {DashboardResources} from './dashboardShortcuts.jsx';

export function DashboardAttention({channels,failures,failed,onChannel,onDelivery,onFailures}) {
 const unhealthy=channels.filter(needsAttention),recipients=(failures?.items||[]).flatMap(event=>(event.recipients||[]).filter(recipient=>recipient.status==='failed').map(recipient=>({...recipient,event_id:event.id})));
 const ready=failures!==null;
 return <section className="panel dashboard-attention" aria-label="Delivery issues"><div className="panel-heading"><h2>{failed||unhealthy.length?<AlertTriangle size={18}/>:<CheckCircle2 size={18}/>} Needs attention</h2>{failed>0&&<button className="view-all" onClick={onFailures}>View {failed} failed deliveries</button>}</div>
 {!ready?<p className="helptext">Loading delivery issues…</p>:!failed&&!unhealthy.length?<p className="healthy-summary"><CheckCircle2 size={17}/> No failed deliveries in this period. Channels are healthy.</p>:<>{unhealthy.slice(0,3).map(channel=><div className="attention-row" key={channel.id}><AlertTriangle size={18}/><div><strong>{channel.name}</strong><p>{channel.health?.last_error||'Channel is waiting for recovery.'}</p><small>Current channel health</small></div><button className="secondary compact" onClick={()=>onChannel(channel)}>Review channel</button></div>)}{unhealthy.length>3&&<p className="helptext">{unhealthy.length-3} more channels need attention.</p>}{recipients.slice(0,3).map(recipient=><div className="attention-row" key={recipient.id}><AlertTriangle size={18}/><div><strong>{recipient.channel_name}</strong><p>{recipient.error||'Delivery failed. Open the attempt history for details.'}</p><small>Failed delivery · {recipient.created_at?new Date(recipient.created_at).toLocaleString():'Selected period'}</small></div><button className="secondary compact" onClick={()=>onDelivery(recipient)}>View failure</button></div>)}{failed>0&&!recipients.length&&<button className="link" onClick={onFailures}>Inspect failed deliveries in the selected period</button>}</>}
 </section>;
}

