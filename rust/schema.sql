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
create or replace function dt2.read_card() returns jsonb language sql stable as $$
 select jsonb_build_object('phase',phase,'ticket',ticket,'card',case when phase='ready' then card end) from dt2.session
$$;
create or replace function dt2.submit(token uuid, action text, score integer default null)
returns text language plpgsql as $$
begin
 update dt2.session set phase='queued',command=action,rating=score
 where ticket=token and (
  (action='start' and phase in ('idle','done') and score is null)
  or (action='grade' and phase='ready' and score between 1 and 4)
  or (action='stop' and phase in ('ready','inspect') and score is null));
 if not found then return 'rejected'; end if;
 perform pg_notify('dt2_in','');
 return 'queued';
end $$;
revoke all on all functions in schema dt2 from public;
