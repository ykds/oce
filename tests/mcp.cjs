const {spawn} = require("node:child_process");
const assert = require("node:assert/strict");
const {createInterface} = require("node:readline");
const fs = require("node:fs");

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
  if(process.env.MCP_CHECK==="permissions" && ![1,5,6,8,12].includes(i))return;
  if (process.env.MCP_CHECK!=="permissions" && i !== 1) {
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
    if(process.env.MCP_CHECK==="permissions"){
      const enabled=i===6||i===8;
      const tools=(await rpc("tools/list")).tools;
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
