const {spawn} = require("node:child_process");
const assert = require("node:assert/strict");
const {createInterface} = require("node:readline");
const fs = require("node:fs");

const mode=process.env.MCP_CHECK;
const legacy=["permissions","ddl","sql","mongo"].includes(mode);
const grants=".tools/sandbox/mcp-permissions.json";
const reads={connections:true,tables:true,describe:true,query:true,batch:true,insert:false,update:false,delete:false};
const upgraded={...reads,insert:true,update:true,delete:true,ddl:true};
let lastGrant;
module.exports = async function checkMcp(i, calls, ports) {
  const socket = ".tools/OCE-mcp.sock";
  if (process.env.MCP_CHECK==="switch") {
    const db=[null,null,null,"analytics","analytics",null,"default",null][i];
    assert.equal(fs.existsSync(socket),!!db,"listener for "+db);
    if(db){
      const rpc={jsonrpc:"2.0",id:1,method:"tools/call",params:{name:"oce_connections",arguments:{}}};
      const out=require("node:child_process").execFileSync("target/debug/oce",["--mcp"],{input:JSON.stringify(rpc)+"\n",encoding:"utf8"});
      const result=JSON.parse(JSON.parse(out).result.content[0].text);
      assert.deepEqual(result.connections.map(x=>x.database),[db]);
      assert.notEqual(result.connections[0].connection,lastGrant);
      lastGrant=result.connections[0].connection;
    }
    return;
  }
  const permissionsCheck=legacy||mode==="groups";
  if(legacy && ![1,3,5,7].includes(i))return;
  if(mode==="groups" && ![1,4,9,10,12,16,17,19,21].includes(i))return;
  if (!permissionsCheck && i !== 1) {
    assert(!fs.existsSync(socket), "no listener outside a share");
    return;
  }
  assert.equal(fs.statSync(socket).mode & 0o777, 0o600);
  const child = spawn("target/debug/oce", ["--mcp"], {stdio:["pipe","pipe","inherit"]});
  const lines = createInterface({input:child.stdout})[Symbol.asyncIterator]();
  let id=0;
  async function rpc(method,params={}) {
    child.stdin.write(JSON.stringify({jsonrpc:"2.0",id:++id,method,params})+"\n");
    const reply = JSON.parse((await lines.next()).value);
    assert.equal(reply.id,id);
    return reply.result;
  }
  async function call(name,args={},fail=false) {
    const result=await rpc("tools/call",{name,arguments:args});
    assert.equal(result.isError,fail,result.content[0].text);
    if(!fail)return JSON.parse(result.content[0].text);
  }
  try {
    assert.equal((await rpc("initialize",{protocolVersion:"2025-06-18"})).protocolVersion,"2025-06-18");
    child.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    if(mode==="groups"){
      const config=JSON.parse(fs.readFileSync(grants,"utf8"));
      const tools=(await rpc("tools/list")).tools;
      const names=tools.map(t=>t.name);
      const readOnly=i>=19,db=i<10;
      if(db)assert.deepEqual(config,upgraded,"opening or cancelling must not migrate legacy grants");
      if(!db&&!readOnly)assert(config.ddl && !config.database && config.insert && config.update && config.delete);
      for(const name of ["oce_sql","oce_mongo"]){
        assert.equal(names.includes(name),readOnly);
        if(readOnly)assert(tools.find(t=>t.name===name).annotations.readOnlyHint);
      }
      for(const op of ["insert","update","delete"])
        for(const suffix of ["","_many"])assert.equal(names.includes("oce_"+op+suffix),!readOnly);
      const ddl=tools.find(t=>t.name==="oce_ddl");
      assert.equal(!!ddl,!readOnly);
      if(ddl)assert.equal(ddl.inputSchema.properties.action.enum.includes("create_database"),db);
      const before=calls.length,connection="default";
      await call("oce_sql",{connection,sql:"DROP TABLE devices"},true);
      await call("oce_ddl",{connection,action:"create_database",database:"fixture"},!db);
      await call("oce_ddl",{connection,action:"create_index",table:"devices",index:"ix",fields:["ts"]},readOnly);
      await call("oce_sql",{connection,sql:"SELECT 1"},!readOnly);
      assert.deepEqual(calls.slice(before),[
        ...(db?["CREATE DATABASE `fixture`"]:[]),
        readOnly?"SELECT 1":"ALTER TABLE `devices` ADD INDEX `ix` `ts` TYPE minmax GRANULARITY 1"
      ]);
      return;
    }
    if(permissionsCheck){
      const native=process.env.MCP_CHECK==="sql" && (i===3||i===5);
      const tools=(await rpc("tools/list")).tools;
      assert.equal(tools.some(t=>t.name==="oce_sql"),native);
      const mongo=process.env.MCP_CHECK==="mongo" && (i===3||i===5);
      const entry=tools.find(t=>t.name==="oce_mongo");
      assert.equal(!!entry,mongo);
      if(mongo){
        assert.equal(entry.annotations.destructiveHint,true);
        assert(!tools.some(t=>["oce_ddl","oce_insert","oce_delete","oce_update"].includes(t.name)));
        const config=JSON.parse(fs.readFileSync(".tools/sandbox/mcp-permissions.json","utf8"));
        assert(config.mongo_write && !config.mongo_query && !config.mongo_ddl);
      }
      const before=calls.length;
      await call("oce_mongo",{connection:"default",command:{find:"devices"}},true);
      await call("oce_mongo",{connection:"default",command:{insert:"devices",documents:[{x:1}]}},true);
      assert.equal(calls.length,before);
      if(process.env.MCP_CHECK==="mongo")return;
      const run=(sql,fail=true)=>call("oce_sql",{connection:"default",sql},fail);
      await run("SELECT * FROM devices");
      await run("ALTER TABLE devices DELETE WHERE id=1");
      await run("DROP TABLE other.devices");
      await run("DROP TABLE devices; SELECT 1");
      assert.equal(calls.length,before);
      if(process.env.MCP_CHECK==="sql"){
        assert(!tools.some(t=>t.name==="oce_ddl"));
        const sql="/* native */ ALTER TABLE devices ADD COLUMN v Int32 DEFAULT 1";
        await run(sql,!native);
        assert.deepEqual(calls.slice(before),native?[sql]:[]);
        return;
      }
    }
    if(process.env.MCP_CHECK==="ddl"){
      const enabled=i===3||i===5;
      const tools=(await rpc("tools/list")).tools;
      assert.equal(tools.some(t=>t.name==="oce_ddl"),enabled);
      assert(!tools.some(t=>/^oce_(insert|update|delete)/.test(t.name)));
      assert.equal(tools.some(t=>t.name==="oce_query"),!enabled);
      const connection="default", table="metrics";
      const run=(action,args,fail=false)=>call("oce_ddl",{connection,action,...args},fail);
      const before=calls.length;
      await run("drop_database",{database:"other"},true);
      await run("drop_table",{table:"devices",sql:"DROP TABLE devices"},true);
      await call("oce_insert",{connection,table:"devices",values:{x:1}},true);
      if(!enabled)await run("drop_table",{table:"devices"},true);
      assert.equal(calls.length,before);
      if(!enabled)return;
      const catalog=async()=> (await call("oce_tables",{connection,search:table})).tables;
      assert.deepEqual(await catalog(),[]);
      await run("create_database",{database:"demo"});
      await run("create_table",{table,columns:[{name:"ts",type:"DateTime"}],primary_key:["ts"]});
      assert.deepEqual(await catalog(),[{table,schema:connection}]);
      await run("alter_table",{table,add:{name:"value",type:"Int32"}});
      await run("create_index",{table,index:"ix",fields:["value"]});
      await run("drop_index",{table,index:"ix"});
      await run("alter_table",{table,drop:"value"});
      await run("truncate_table",{table});
      await run("drop_table",{table});
      assert.deepEqual(await catalog(),[]);
      await run("drop_table",{table},true);
      assert.deepEqual(calls.slice(before),[
        "CREATE DATABASE `demo`",
        "CREATE TABLE `metrics` (`ts` DateTime) ENGINE = MergeTree ORDER BY (`ts`)",
        "ALTER TABLE `metrics` ADD COLUMN `value` Int32",
        "ALTER TABLE `metrics` ADD INDEX `ix` `value` TYPE minmax GRANULARITY 1",
        "ALTER TABLE `metrics` DROP INDEX `ix`",
        "ALTER TABLE `metrics` DROP COLUMN `value`",
        "TRUNCATE TABLE `metrics`",
        "DROP TABLE `metrics`",
      ]);
      if(i===3){
        await run("drop_database",{database:connection});
        assert.equal(calls.at(-1),"DROP DATABASE `default`");
        assert.deepEqual((await call("oce_connections")).connections,[]);
        await run("create_database",{database:"again"},true);
      }
      return;
    }
    if(process.env.MCP_CHECK==="permissions"){
      const enabled=i===3||i===5;
      const tools=(await rpc("tools/list")).tools;
      assert.equal(tools.some(t=>t.name==="oce_ddl"),false);
      assert.equal(tools.some(t=>t.name==="oce_insert"),enabled);
      assert.equal(tools.some(t=>t.name==="oce_insert_many"),enabled);
      assert.equal(tools.some(t=>t.name==="oce_update_many"||t.name==="oce_delete_many"),false);
      assert.equal(tools.some(t=>t.name==="oce_batch"),!enabled);
      assert.equal(tools.some(t=>t.name==="oce_query"),!enabled);
      const args={connection:"default",table:"devices"};
      const before=calls.length;
      await call("oce_delete",{...args,filter:{id:1}},true);
      await call("oce_delete_many",{...args,filter:{id:{$in:[1,2]}}},true);
      await call("oce_update_many",{...args,filter:{id:1},values:{id:2}},true);
      await call("oce_update",{...args,filter:{id:1},values:{id:2}},true);
      if(enabled){
        assert.equal(tools.find(t=>t.name==="oce_insert").annotations.readOnlyHint,false);
        await call("oce_query",args,true);
        await call("oce_batch",{connection:"default",queries:[{table:"devices"}]},true);
      }
      await call("oce_insert",{...args,values:{id:1}},!enabled);
      await call("oce_insert_many",{...args,rows:[{id:2},{id:3}]},!enabled);
      assert.deepEqual(calls.slice(before),enabled?["INSERT INTO `devices` (`id`) VALUES (1)","INSERT INTO `devices` (`id`) VALUES (2), (3)"]:[]);
      return;
    }
    assert.deepEqual((await rpc("tools/list")).tools.map(t=>t.name).sort(),["oce_batch","oce_connections","oce_describe","oce_favorites","oce_query","oce_run_favorite","oce_tables"]);
    const {connections}=await call("oce_connections");
    assert.equal(connections.length,1);
    assert.deepEqual(Object.keys(connections[0]).sort(),["alias","connection","database","engine","name"]);
    const {connection}=connections[0];
    assert.equal((await call("oce_tables",{connection})).tables[0].table,"devices");
    const args={connection,table:"devices",filter:{ts:{$gte:100}},sort:"ts",descending:true,limit:5};
    for (const bad of [{connection:"stale"},{table:"private"},{sql:"DELETE FROM devices"},{limit:201},{filter:{ts:"' OR 1=1"}}])
      await call("oce_query",{...args,...bad},true);
    const before=calls.length;
    const times=[];
    for(let n=0;n<6;n++){
      const start=performance.now();
      const result=await call("oce_query",args);
      times.push((performance.now()-start).toFixed(2));
      assert.equal(result.client_reused,n>0);
      assert.equal(result.rows.length,1);
    }
    assert.equal(calls.length-before,6);
    assert(calls.slice(before).every(q=>q==="SELECT * FROM `devices` WHERE `ts` >= 100 ORDER BY `ts` DESC LIMIT 6"));
    assert.equal(new Set(ports.slice(before)).size,1);
    console.log("MCP round trips in ms (local fixture)",times);
    const alias=connections[0].alias;
    assert.equal(alias,"Development/default");
    assert.equal((await call("oce_tables",{connection:"default"})).tables[0].table,"devices");
    const meta={connection:alias,table:"devices"};
    const initial=calls.length;
    const first=await call("oce_describe",meta);
    assert.equal(first.cached,false);
    assert.equal(first.fields[0].name,"ts");
    assert.equal((await call("oce_describe",{...meta,connection})).cached,true);
    assert.equal(calls.length,initial+1);
    assert.equal((await call("oce_describe",{...meta,refresh:true})).cached,false);
    assert.equal(calls.length,initial+2);
    const batch={connection:alias,queries:[{table:"devices",limit:1},{table:"private"},{table:"devices",count:true}]};
    const {results}=await call("oce_batch",batch);
    assert.equal(results.length,3);
    assert(results[0].rows && results[0].client_reused);
    assert(results[1].error);
    assert(results[2].rows && results[2].client_reused);
    assert(calls.at(-1).startsWith("SELECT COUNT(*)"));
    for (const queries of [[],Array(9).fill({table:"devices"})])
      await call("oce_batch",{connection,queries},true);
    await call("oce_describe",{connection,table:"private"},true);
    assert.equal(calls.length,initial+4);
    assert.equal(new Set(ports.slice(before)).size,1);
  } finally {child.stdin.end();}
};

// Reopen the app with exact legacy subsets that the new five checkboxes cannot synthesize.
module.exports.seed=function(i){
  if(mode==="groups" && i===0)fs.writeFileSync(grants,JSON.stringify(upgraded));
  if(!legacy)return;
  const subset={permissions:{insert:true},ddl:{ddl:true},sql:{sql_ddl:true},mongo:{mongo_write:true}};
  if(i===0||i===6)fs.writeFileSync(grants,JSON.stringify(reads));
  if(i===2)fs.writeFileSync(grants,JSON.stringify({...reads,query:false,batch:false,...subset[mode]}));
};
