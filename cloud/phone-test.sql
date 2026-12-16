-- Run once in an empty Supabase Free project. No Anki access or hosting needed.
begin;
create schema if not exists decktalk_trial;
revoke all on schema decktalk_trial from public;
create table if not exists decktalk_trial.quiz (
 n integer primary key, ticket uuid unique not null default gen_random_uuid(),
 question text not null, answer text not null, grade text
);
alter table decktalk_trial.quiz enable row level security;
revoke all on decktalk_trial.quiz from public;
truncate decktalk_trial.quiz;
insert into decktalk_trial.quiz(n,question,answer) values
 (1,'How many votes are a majority in a five-node Raft cluster?','Three'),
 (2,'Which Kubernetes metadata field protects against stale updates?','resourceVersion'),
 (3,'Which HTTP status code signals a conflict?','409');
create or replace function decktalk_trial.next_card() returns jsonb
language sql stable security invoker set search_path=pg_catalog as $$
 select coalesce((select jsonb_build_object('ticket',ticket,'question',question)
 from decktalk_trial.quiz where grade is null order by n limit 1),
 (select jsonb_object_agg(n,grade) from decktalk_trial.quiz))
$$;
create or replace function decktalk_trial.reference(p uuid) returns text
language sql stable security invoker set search_path=pg_catalog as $$
 select answer from decktalk_trial.quiz where ticket=p and grade is null
$$;
create or replace function decktalk_trial.rate(p uuid,g text) returns jsonb
language plpgsql security invoker set search_path=pg_catalog as $$
begin
 update decktalk_trial.quiz set grade=g where ticket=p and grade is null
 and n=(select min(n) from decktalk_trial.quiz where grade is null)
 and g in ('Again','Hard','Good','Easy');
 if not found then return '{"error":"stale or invalid"}'::jsonb; end if;
 return decktalk_trial.next_card();
end $$;
revoke execute on all functions in schema decktalk_trial from public;
commit;
