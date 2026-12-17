create schema if not exists dt2;
revoke all on schema dt2 from public;
create table if not exists dt2.session (
 singleton boolean primary key default true check(singleton),
 phase text not null default 'idle', ticket uuid not null default gen_random_uuid(),
 card jsonb, command text, rating integer, changed bigint not null default 0,
 requested bigint not null default 0, last_request timestamptz, flush boolean not null default false
);
insert into dt2.session(singleton) values(true) on conflict do nothing;
revoke all on dt2.session from public;
-- Idempotent migration, including from releases with an in-flight command.
alter table dt2.session add column if not exists bridge_until timestamptz;
alter table dt2.session add column if not exists issued_at timestamptz not null default clock_timestamp();
create table if not exists dt2.commands (
 ticket uuid primary key,
 action text not null check(action in ('start','grade','stop')),
 score integer,
 state text not null check(state in ('queued','attempted','completed','uncertain','cancelled')),
 queued_at timestamptz not null default clock_timestamp(),
 attempted_at timestamptz,
 finished_at timestamptz
);
revoke all on dt2.commands from public;
create or replace function dt2.read_card() returns jsonb language sql stable as $$
 select case when bridge_until is null or bridge_until <= now()
   then jsonb_build_object('phase','offline','ticket',null,'card',null)
   when phase='ready' and issued_at <= now()-interval '15 minutes'
   then jsonb_build_object('phase','expired','ticket',null,'card',null)
   else jsonb_build_object('phase',phase,'ticket',ticket,'card',case when phase='ready' then card end)
 end from dt2.session
$$;
create or replace function dt2.submit(token uuid, action text, score integer default null)
returns text language plpgsql as $$
begin
 update dt2.session set phase='queued',command=action,rating=score
 where ticket=token and bridge_until > clock_timestamp() and (
  (action='start' and phase in ('idle','done') and score is null)
  or (action='grade' and phase='ready' and score between 1 and 4
      and issued_at > clock_timestamp()-interval '15 minutes')
  or (action='stop' and phase in ('ready','inspect') and score is null));
 if not found then return 'rejected'; end if;
 insert into dt2.commands(ticket,action,score,state) values(token,action,score,'queued');
 perform pg_notify('dt2_in','');
 return 'queued';
end $$;
revoke all on all functions in schema dt2 from public;

-- No text, ticket, deck or user data in the analytics history.
create table if not exists dt2.activity (
  at_time timestamptz not null default clock_timestamp(),
  started boolean not null, presented boolean not null,
  score integer, uncertain boolean not null
);
revoke all on dt2.activity from public;
create index if not exists activity_clock on dt2.activity(at_time);
create or replace function dt2.record_activity() returns trigger language plpgsql as $$
begin
 if old.phase='working' and new.phase in ('ready','done','inspect') then
   insert into dt2.activity(started,presented,score,uncertain)
   values(old.command='start' and new.phase='ready',new.phase='ready',
   case when old.command='grade' and new.phase<>'inspect' then old.rating end,new.phase='inspect');
 end if;
 return new;
end $$;
create or replace trigger activity_history after update on dt2.session
for each row execute function dt2.record_activity();
create or replace view dt2.today as
select count(*) filter(where started) as sessions,count(*) filter(where presented) as questions,
count(score) as grades,count(*) filter(where score=1) as again,
count(*) filter(where score=2) as hard,count(*) filter(where score=3) as good,
count(*) filter(where score=4) as easy,count(*) filter(where uncertain) as inspections
from dt2.activity where at_time >= date_trunc('day',now(),'Europe/Berlin');

-- Agent discovery: one read-only-for-public row, maintained by Rust on startup.
create table if not exists dt2.agent_instructions (
  singleton boolean primary key default true check(singleton),
  protocol_version integer not null check(protocol_version > 0),
  product_version text not null,
  instructions text not null check(octet_length(instructions) <= 32768),
  updated_at timestamptz not null default clock_timestamp()
);
revoke all on dt2.agent_instructions from public;
alter table dt2.agent_instructions enable row level security;

-- Diagnostic snapshots are separate from review state. Only the dashboard
-- confirmation path inserts rows. Never enqueue uploads in session triggers.
create table if not exists dt2.diagnostics (
  id uuid primary key,
  uploaded_at timestamptz not null default clock_timestamp(),
  snapshot jsonb not null check (jsonb_typeof(snapshot->'logs')='array'
    and jsonb_typeof(snapshot->'metrics')='string'
    and snapshot ?& array['logs','metrics']
    and octet_length(snapshot::text) <= 2097152)
);
revoke all on dt2.diagnostics from public;
alter table dt2.diagnostics enable row level security;
create index if not exists diagnostics_uploaded_at on dt2.diagnostics(uploaded_at desc);
