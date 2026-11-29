pragma journal_mode = wal;
begin;
  create table sessions (
    id text primary key,
    harness text not null,
    harness_session text not null,
    cwd text not null,
    -- A title the person gave it; a harness's own never overwrites it.
    title text,
    -- 1 once its harness keeps it (a turn, or the harness listed it), else 0.
    kept integer not null,
    unique (harness, harness_session)
  );
  create table harness_facts (
    harness text primary key,
    facts text not null
  );
  pragma user_version = 5;
commit;
insert into sessions (id, harness, harness_session, cwd, kept) values ('2ebebf9b-244e-4ce8-89d2-3a28a69a3541', 'claude-code', 'sess-one', '/home/p/app', 1);
insert into sessions (id, harness, harness_session, cwd, kept) values ('af4a1967-ae00-4173-b606-a2e68a8ccfac', 'codex', 'thr_1', '/home/p/other', 1);
update sessions set title = 'Fix the login' where id = 'af4a1967-ae00-4173-b606-a2e68a8ccfac';
insert into sessions (id, harness, harness_session, cwd, kept) values ('c6b7d407-4368-4d36-af1c-43a0c239362d', 'codex', 'gone', '/home/p/app', 0);
insert into sessions (id, harness, harness_session, cwd, kept) values ('033f6766-ef2a-4a5c-bc88-023b5d82d32b', 'claude-code', 'before', '/home/p/app', 1);
update sessions set harness = 'codex', harness_session = 'after', kept = 0 where id = '033f6766-ef2a-4a5c-bc88-023b5d82d32b';
delete from sessions where id = 'c6b7d407-4368-4d36-af1c-43a0c239362d';
insert into harness_facts (harness, facts) values ('codex', '{"options":[{"configId":"model","name":"Model","type":"select","currentValue":"gpt-5","options":[{"value":"gpt-5","name":"GPT-5"},{"value":"gpt-5-mini","name":"GPT-5 mini","description":"Faster"}]},{"configId":"fast","name":"Fast mode","type":"boolean","currentValue":false}],"optionsAt":"0.40.0"}');
update harness_facts set facts = '{"options":[{"configId":"model","name":"Model","type":"select","currentValue":"gpt-5","options":[{"value":"gpt-5","name":"GPT-5"},{"value":"gpt-5-mini","name":"GPT-5 mini","description":"Faster"}]},{"configId":"fast","name":"Fast mode","type":"boolean","currentValue":false}],"optionsAt":"0.40.0","authMethods":[{"type":"agent","methodId":"chatgpt","name":"Sign in with ChatGPT"}]}' where harness = 'codex';
insert into harness_facts (harness, facts) values ('claude-code', '{"authMethods":[{"type":"terminal","methodId":"login","name":"Log in","args":["/login"]}]}');
insert into harness_facts (harness, facts) values ('broken', '{not json');
insert into harness_facts (harness, facts) values ('wrong-shape', '{"options":[{"name":"no id"}]}');
pragma wal_checkpoint(truncate);
