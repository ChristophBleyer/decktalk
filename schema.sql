create schema if not exists decktalk;
revoke all on schema decktalk from public;
create table if not exists decktalk.slot (
 id boolean primary key default true check(id),
 ticket uuid not null, state text not null, question text not null, answer text not null,
 reviewed int not null, expires timestamptz not null, grade text
);
revoke all on decktalk.slot from public;
alter table decktalk.slot enable row level security;

create or replace function decktalk.current_card() returns jsonb
language sql stable security invoker set search_path=pg_catalog as $$
 select coalesce((select jsonb_build_object('state',state,'reviewed',reviewed) ||
 case when state='ready' then jsonb_build_object('ticket',ticket,'question',question)
 else '{}'::jsonb end from decktalk.slot where expires>now()),'{"state":"offline"}'::jsonb)
$$;
create or replace function decktalk.reference(p uuid) returns text
language sql stable security invoker set search_path=pg_catalog as $$
 select answer from decktalk.slot where ticket=p and state='ready' and expires>now()
$$;
create or replace function decktalk.submit(p uuid,g text) returns text
language plpgsql security invoker set search_path=pg_catalog as $$
begin
 if g is null or g not in ('Again','Hard','Good','Easy','Stop') then return 'invalid'; end if;
 update decktalk.slot set grade=g,state='queued'
 where ticket=p and state='ready' and expires>clock_timestamp();
 if not found then return 'stale'; end if;
 perform pg_notify('decktalk_grade','');
 return 'queued';
end $$;
revoke execute on all functions in schema decktalk from public;

-- Cloud sessions require a fresh request from the phone.
create or replace function decktalk.start_review() returns text
language plpgsql security invoker set search_path=pg_catalog as $$
begin
 update decktalk.slot set state='starting', expires=now()+interval '2 minutes'
 where state in ('idle','done','stopped') and expires>now();
 if not found then return 'busy or offline'; end if;
 perform pg_notify('decktalk_grade','');
 return 'starting';
end $$;
revoke execute on function decktalk.start_review() from public;
