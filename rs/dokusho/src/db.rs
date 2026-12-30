use anyhow::Result;
use rusqlite::Connection;
use std::path::Path;

const SCHEMA: &str = "
create table if not exists meta(k text primary key,v int);
create table if not exists sources(id text primary key,title text,lang text,role text,translation_of text,pdf text,added real,seconds text);
create table if not exists pages(src text,pdf int,part text,label text,primary key(src,pdf));
create table if not exists sections(src text,key text,title text,pdf int,ord int);
create table if not exists paras(src text,n int,sec text,pdf int,pdf_end int,text text,primary key(src,n));
create table if not exists sents(src text,n int,para int,pdf int,pdf_end int,text text,primary key(src,n));
create table if not exists align(src text,s0 int,s1 int,tr text,t0 int,t1 int,score real);
create table if not exists terms(src text,term text,sub text,part text,pages text,tr text,tr_src text,weight real,how text);
create table if not exists related(src text,para int,src2 text,para2 int,score real);
create index if not exists i3 on related(src,para);
create index if not exists i1 on align(src,s0); create index if not exists i2 on align(tr,t0);";

/// 会のデータを開く。無ければ作る。
pub fn open(club: &Path) -> Result<Connection> {
    std::fs::create_dir_all(club)?;
    let c = Connection::open(club.join("club.db"))?;
    c.execute_batch("pragma journal_mode=wal; pragma busy_timeout=20000;")?;
    c.execute_batch(SCHEMA)?;
    for (t, col) in [("sources", "stage"), ("pages", "head"), ("sources", "kind"), ("sources", "url"), ("sources", "file")] {
        let has = c.prepare(&format!("select 1 from pragma_table_info('{t}') where name=?"))?.exists([col])?;
        if !has {
            c.execute_batch(&format!("alter table {t} add column {col} text"))?;
        }
    }
    Ok(c)
}

/// 中身が変わった印。読んでいる側はこの数を見て読み直す。
pub fn bump(c: &Connection) -> Result<()> {
    c.execute("insert into meta values('rev',1) on conflict(k) do update set v=v+1", [])?;
    Ok(())
}
pub fn rev(c: &Connection) -> i64 {
    c.query_row("select v from meta where k='rev'", [], |r| r.get(0)).unwrap_or(0)
}
