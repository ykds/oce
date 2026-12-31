const {chromium}=require("playwright"),fs=require('node:fs'),{spawn}=require('node:child_process'),assert=require('node:assert/strict');
const wait=ms=>new Promise(r=>setTimeout(r,ms));
(async()=>{
 fs.mkdirSync(".tools/sandbox",{recursive:true});
 if(process.env.MCP_CHECK)require("./mcp.cjs").seed(0);
 const favoritesFile=".tools/sandbox/favorites.json";
 if(process.env.FAVORITES_CHECK||process.env.QUICK_FAVORITES)assert(!fs.existsSync(favoritesFile),"use a clean favorites fixture");
 if(process.env.MCP_CHECK){
   const dir=".tools/sandbox/mcp-check/.codex";
   fs.mkdirSync(dir,{recursive:true});
   const bin=require("node:path").resolve("target/debug/oce");
   fs.writeFileSync(dir+"/config.toml",'[mcp_servers.oce]\ncommand = '+JSON.stringify(bin)+'\nargs = ["--mcp"]\n');
 }
 if(process.env.MCP_INSTALL_CHECK || process.env.MCP_PREVIEW){
   const dir=".tools/sandbox/agents";
   if(process.env.MCP_INSTALL_CHECK){
     fs.mkdirSync(dir+"/.codex",{recursive:true});
     const file=dir+"/.codex/config.toml";
     if(!fs.existsSync(file)) fs.writeFileSync(file,process.env.MCP_INSTALL_CHECK==="workspace"
       ? 'sandbox_mode = "workspace-write"\napproval_policy = "on-request"\n'
       : 'default_permissions = "team"\n[permissions.team]\nextends = ":workspace"\n');
   }
   for (const bin of [".local/bin/agy",".local/bin/claude",".nvm/versions/node/v24/bin/codex",".nvm/versions/node/v24/bin/opencode","Applications/Visual Studio Code.app/Contents/Info.plist"]) {
     const file=dir+"/"+bin;
     fs.mkdirSync(require("node:path").dirname(file),{recursive:true});
     fs.writeFileSync(file,"",{mode:0o700});
   }
 }
 fs.writeFileSync(".tools/action","capture");
 const ports=[],targets=[],calls=[],input=require("node:crypto").randomBytes(8).toString("hex");
 const auth=[];let releaseRefresh;
 process.env.OCE_TEST_INPUT=process.env.GROUP_CHECK?"X":input;
 if(process.env.COLUMN_CHECK)process.env.OCE_TEST_INPUT=process.env.OCE_SCHEMA_FIXTURE
   ? "select * from public.devices d where d.dev"
   : process.env.TD_CHECK?"select * from devices where ti":"select * from devices a join events b on b.ti";

 const server=require("node:http").createServer((req,res)=>{
 let body="";req.on("data",b=>body+=b);req.on("end",()=>{calls.push(body);ports.push(req.socket.remotePort);
 if(process.env.AUTH){
 const valid=req.headers.authorization==="Basic "+Buffer.from("demo:"+input).toString("base64");
 auth.push(valid);
 if(!valid){res.writeHead(401);res.end();return}
 }
 if(process.env.FAIL_ONCE&&calls.length===1){res.writeHead(503);res.end("Test unavailable");return;}
 const catalog=[["database","name"],["String","String"]];
 const db=new URL(req.url,"http://localhost").searchParams.get("database");
 targets.push(db);
 if(process.env.FAIL_SWITCH && db==="analytics"){res.writeHead(403);res.end("Catalog denied");return}
 if(process.env.LONG_TABLE)catalog.push(["public","eaas_vpp_balance_task_devices"],["public","eaas_vpp_balance_task_executions"],["public","eaas_vpp_balance_tasks"],["public","eaas_vpp_configs"],["public","eaas_vpp_device_groups"],["public","eaas_vpp_devices"],["public","eaas_vpp_roles"],["public","eaas_vpp_users"],["audit","devices"]);
 else if(process.env.OCE_SCHEMA_FIXTURE)catalog.push(["public","devices"],["public","events"],["public","users"],["audit","devices"],["audit","event_log"],["information_schema","tables"],["pg_catalog","pg_class"]);
 else if(!process.env.EMPTY)catalog.push([db,"devices"],[db,"events"]);
 const mongoPage=process.env.OCE_MONGO_FIXTURE&&body.trim()&&body!=="SHOW DATABASES"?JSON.parse(body):{};
 const offset=Number(body.match(/OFFSET (\d+)/i)?.[1]??0);
 const data=process.env.PAGE_CHECK?[["id","name"],["UInt32","String"],...Array.from({length:Math.min(201,Math.max(0,237-offset))},(_,i)=>[offset+i+1,"meter-"+(offset+i+1)])]:process.env.ZERO?[["task_id","task_type","vpp_device_id","iot_id","dispatch_status","skip_reason","exec_status","result_reason","finished_at","created_at","updated_at"],Array(11).fill("String")]:process.env.WIDE?[["id","device_name","status","created_at","location","description"],["UInt32","String","String","DateTime","String","String"],...Array.from({length:200},(_,i)=>[i+1,"Sensor "+(i+1),i%2?"Ready":"Idle","2026-12-18 14:20:38","上海","Device telemetry · sample row "+(i+1)])]:[["1"],["UInt8"],[1]];
 const fields=[["column_name","data_type","is_nullable","column_default"],Array(4).fill("String"),...["device_id","device_name","owner_id","model","description","region","status","version","last_seen","created_at","updated_at"].map((name,i)=>[name,i>=8?"timestamp":"text",i===4?"YES":"NO",i===6?"'online'::text":i===9?"now()":null])];
 const rows=body==="SHOW DATABASES"?[["name"],["String"],["default"],["analytics"]]:process.env.OCE_MONGO_FIXTURE?(body.trim()===""?[["Collection"],["String"],["devices"]]:[["Document"],["String"],...Array.from({length:process.env.PAGE_CHECK?Math.min(mongoPage.limit,237-mongoPage.skip):40},(_,n)=>{const i=n+(mongoPage.skip??0);return [JSON.stringify({_id:{$oid:(i+1).toString(16).padStart(24,"0")},id:"sensor-"+(i+1),site:"上海",active:true,updated:{$numberLong:"1713348379132605358"},tags:["power","meter"],note:"数据".repeat(100)})]})]):body.includes("SELECT 84 AS answer")?[["answer"],["UInt8"],[84]]:body.toLowerCase().includes("select 42 as answer")?[["answer"],["UInt8"],[42]]:body.includes("FROM information_schema.columns")?fields:body.includes("system.tables")||body.includes("FROM information_schema.tables")?catalog:data;
 if(process.env.MCP_CHECK && body==="DESCRIBE `devices`"){
   if(process.env.TD_CHECK)res.end(JSON.stringify({code:0,column_meta:[["Field"],["Type"],["Length"],["Note"]],data:[["ts","TIMESTAMP",8,""]]}));
   else res.end('["name","type","comment"]\n["String","String","String"]\n["ts","DateTime","timestamp"]\n');
   return;
 }
 if(process.env.COLUMN_CHECK && body.startsWith("DESCRIBE ")){
   if(process.env.TD_CHECK)res.end(JSON.stringify({code:0,column_meta:[["field",8,64]],data:[["time"],["load_vehicle"]]}));
   else res.end('["name","type"]\n["String","String"]\n["time","DateTime"]\n');
   return;
 }
 if(process.env.TD_CHECK){
 if(process.env.TD_SAVE_CHECK && body==="SELECT 42 AS answer"){
   res.end(JSON.stringify({code:0,column_meta:[["answer","INT",4]],data:[[42]]}));
   return;
 }
 if(process.env.TD_SAVE_CHECK && body.includes("FROM information_schema.ins_stables")){
   if(process.env.TD_SAVE_CHECK==="delay")releaseRefresh=()=>res.end(JSON.stringify({code:0,data:[["meters"]]}));
   else {res.writeHead(503);res.end("catalog unavailable")}
   return;
 }
 const tables=process.env.TD_CATALOG_CHECK
   ? Array.from({length:Math.min(201,237-offset)},(_,i)=>["meter_"+(offset+i)])
   : [["devices"]];
 const names=body.includes("FROM information_schema.ins_tables")?tables:
   body.includes("FROM information_schema.ins_stables")?(process.env.TD_CATALOG_CHECK?[["meters"]]:[["devices"]]):null;
 res.end(JSON.stringify({code:0,column_meta:names?[["name"]]:[["id"],["name"]],data:names??data.slice(2)}));return;
 }
 const finish=()=>res.end(rows.map(r=>JSON.stringify(r)).join("\n")+"\n");
 if(process.env.STABLE&&calls.length===2)releaseRefresh=finish;else finish()})
 });
 await new Promise(r=>server.listen(0,"127.0.0.1",r));
 const demo={id:"demo",name:"Development",engine:"ClickHouse",host:"127.0.0.1",port:server.address().port,db:process.env.BLANK?"":"default",user:"",auth:"",tls:false,ws:false,remember:false};
 if(process.env.OCE_SCHEMA_FIXTURE)Object.assign(demo,{engine:"Postgres",db:"app"});
 if(process.env.OCE_MONGO_FIXTURE) Object.assign(demo,{engine:"MongoDB",db:process.env.BLANK?"":"app"});
 if(process.env.QUICK_FAVORITES){
   const query={connection:demo.id,engine:demo.engine,database:demo.db,collection:process.env.OCE_MONGO_FIXTURE?"devices":"",sql:process.env.OCE_MONGO_FIXTURE?'{"active":true}':"SELECT 42 AS answer"};
   fs.writeFileSync(favoritesFile,JSON.stringify([
     {...query,id:1,name:"另一个连接",connection:"unrelated",sql:"SELECT 0"},
     {...query,id:2,name:"另一个数据库",database:"unrelated",sql:"SELECT 0"},
     {...query,id:3,name:"在线设备"},
     {...query,id:4,name:"最近 24 小时事件",collection:process.env.OCE_MONGO_FIXTURE?"events":"",sql:process.env.OCE_MONGO_FIXTURE?"{}":"SELECT 84 AS answer"}
   ]));
 }
 if(process.env.TD_CHECK)Object.assign(demo,{engine:"TDengine",user:"demo"});
 if(process.env.NODE_CHECK){
   const offline=require("node:net").createServer();
   await new Promise(r=>offline.listen(0,"127.0.0.1",r));
   const port=offline.address().port;
   await new Promise(r=>offline.close(r));
   process.env.OCE_TEST_NODES="127.0.0.1:"+port+",127.0.0.1:"+demo.port;
   if(process.env.NODE_CHECK==="existing"){
     demo.cluster={extra:[{host:demo.host,port:demo.port}]};
     demo.port=port;
   }
 }
 if(process.env.AUTH) demo.user="demo";
 if(process.env.LONG_DB)demo.db="vpp_balancing";
 if(process.env.MODE)demo.remember=process.env.MODE;
 const profiles=process.env.MULTI?[demo,{...demo,id:"metrics",engine:"ClickHouse",name:"Metrics",db:"analytics"},{...demo,id:"local",engine:"Postgres",name:"Local",db:"postgres"}]:[demo];
 fs.writeFileSync(".tools/sandbox/profiles.json",JSON.stringify(profiles));
 // Keep the loopback fixture local so its socket counts reflect the driver pool.
 const bypass=[process.env.NO_PROXY,process.env.no_proxy,"127.0.0.1"].filter(Boolean).join(",");
 let app=spawn("target/debug/oce",[],{stdio:"inherit",env:{...process.env,NO_PROXY:bypass,no_proxy:bypass}});
 app.on("exit",code=>console.log("exit",code));let browser;
 try{
 browser=await chromium.launch({channel:"chrome",headless:true});
 const page=await browser.newPage({viewport:{width:1220,height:790}});
 await page.setContent('<style>body{margin:0}</style><img width="1220" height="790">');
 await page.exposeFunction("send",async value=>{
 const file=".tools/frame.png",old=fs.existsSync(file)?fs.statSync(file).mtimeMs:0;
 fs.writeFileSync(".tools/pending",value);fs.renameSync(".tools/pending",".tools/action");
 for(let i=0;i<400;i++){await wait(100);if(app.exitCode!==null)throw Error("OCE exited before capturing "+value);if(fs.existsSync(file)&&fs.statSync(file).mtimeMs>old)return fs.readFileSync(file).toString("base64")}
 throw Error("no native frame")
 });
 await page.evaluate(()=>{window.draw=async v=>{const img=document.querySelector("img");img.src="data:image/png;base64,"+await send(v);await img.decode()};document.onkeydown=e=>{if(["Enter","Escape"].includes(e.key))window.pending=draw(e.key.toLowerCase())};document.onwheel=e=>window.pending=draw("wheel:"+e.deltaX+","+e.deltaY);document.oncontextmenu=e=>{e.preventDefault();window.pending=draw("right:"+e.clientX+","+e.clientY)};document.onclick=e=>{if(!window.double)window.pending=draw(e.clientX+","+e.clientY)};document.ondblclick=e=>window.pending=draw("double:"+e.clientX+","+e.clientY)});
 await page.evaluate(()=>draw("capture"));
 let folded=false,editorBase,groupRow,prev,sidebar,quickScale,settingsLayout,mongoHeader,editBackground,originalRow,dirtyRow;
 for(const [i,arg] of ["home",...process.argv.slice(2)].entries()){
 if(["tab","save-query","save-as","find-query","paste-nodes","outside","outside-editor","native-esc","icon-off","icon-on","hidden","native-enter","native-text","menu-quick","menu-main","menu-exit","hotkey","quick-preview","mongo-table","mongo-filter","sql-input","sql-next"].includes(arg)){
 if(arg==="quick-preview"){
 quickScale=await page.evaluate(()=>document.querySelector("img").naturalWidth/1220);
 }
 await page.evaluate(v=>draw(v),arg);
 }else if(arg.startsWith("chord-")){
 const binding=".tools/sandbox/shortcut.json";
 const saved=()=>fs.existsSync(binding)?fs.readFileSync(binding,"utf8"):null;
 const before=saved();
 await page.evaluate(v=>draw(v),arg);
 if(arg==="chord-8")assert.equal(saved(),before,"occupied shortcut must leave binding intact");
 else assert.deepEqual(JSON.parse(saved()),{key:arg.slice(6),modifiers:arg==="chord-9"?15:11});
 }else if(arg==="quick-editor"){
 await wait(850);
 await page.evaluate(()=>draw("capture"));
 }else if(arg.startsWith("move:")){
 await page.evaluate(v=>draw(v),arg);
 }else if(arg==="drag-dark" || arg==="drag-light"){
 const dark=arg==="drag-dark";
 const drag=async (action,x)=>page.evaluate(v=>draw(v),action+":"+x+",580");
 const [from,to]=dark?[183,225]:[225,183];
 await drag("down",from);
 await drag("move",to);
 await drag("up",to);
 await wait(350);
 await page.evaluate(()=>draw("capture"));
 assert.equal(fs.readFileSync(".tools/sandbox/theme","utf8"),dark?"dark":"light");
 }else if(arg==="resize-column"){
 const sample=()=>page.screenshot({clip:{x:440,y:432,width:620,height:113}});
 const drag=(action,x)=>page.evaluate(v=>draw(v),action+":"+x+",411");
 const before=await sample();
 await drag("move",551);
 await drag("down",551);
 await drag("move",740);
 await page.evaluate(()=>draw("capture"));
 assert(!before.equals(await sample()),"drag did not move adjacent columns");
 await drag("move",551);
 await drag("up",551);
 await page.evaluate(()=>draw("move:1135,78"));
 await page.evaluate(()=>draw("capture"));
 assert(before.equals(await sample()),"adjacent column changed width after reverse drag");
 }else if(arg==="check-bars"){
 const crop=()=>page.screenshot({clip:{x:320,y:393,width:850,height:28}});
 const edge=()=>page.screenshot({clip:{x:325,y:334,width:300,height:4}});
 const pointer=(action,x,y)=>page.evaluate(v=>draw(v),action+":"+x+","+y);
 const header=await crop(), border=await edge();
 await pointer("move",500,423);
 assert(header.equals(await crop()),"hover covers header");
 await pointer("down",500,423);
 await pointer("move",790,423);
 await pointer("up",790,423);
 assert(!header.equals(await crop()),"drag did not scroll columns");
 await pointer("move",500,336);
 assert(border.equals(await edge()),"editor resize line visible");
 const scrolled=await crop();
 await pointer("down",500,336);
 await pointer("move",500,396);
 await pointer("up",500,396);
 assert(!scrolled.equals(await crop()),"editor resize failed");
 }else if(arg==="restart"){
 fs.writeFileSync(".tools/action","quit");
 for(let j=0;j<100&&app.exitCode===null;j++)await wait(100);
 assert.equal(app.exitCode,0);
 if(process.env.MCP_CHECK)require("./mcp.cjs").seed(i);
 app=spawn("target/debug/oce",[],{stdio:"inherit",env:{...process.env,NO_PROXY:bypass,no_proxy:bypass}});
 await page.evaluate(()=>draw("capture"));
 }else if(i){if(["fixture","invalid","narrow","close-window"].includes(arg)){await page.evaluate(arg=>window.pending=draw(arg),arg)}else if(arg==="escape"){await page.keyboard.press("Escape")}else if(arg==="enter"){await page.keyboard.press("Enter")}else if(arg==="scroll"||arg==="horizontal"){await page.mouse.move(480,560);await page.evaluate(()=>window.pending=null);await page.mouse.wheel(...(arg==="horizontal"?[480,0]:[0,480]));await page.waitForFunction(()=>!!window.pending)}else if(arg.startsWith("right:")){await page.mouse.click(...arg.slice(6).split(",").map(Number),{button:"right"})}else if(arg.startsWith("double:")){await page.evaluate(()=>window.double=true);await page.mouse.dblclick(...arg.slice(7).split(",").map(Number));await page.evaluate(()=>window.double=false)}else await page.mouse.click(...arg.split(",").map(Number));await page.evaluate(()=>window.pending)}
 if(process.env.BACKGROUND && i>=3 && i<process.argv.indexOf("menu-main")-1){
 // The root viewport is hidden. Native checks in the mirror verify window visibility and focus.
 console.log(i,arg,"background");
 continue;
 }
 if(quickScale){
 const size=await page.evaluate(scale=>{const i=document.querySelector("img");i.width=Math.round(i.naturalWidth/scale);i.height=Math.round(i.naturalHeight/scale);return {width:i.width,height:i.height}},quickScale);
 await page.setViewportSize(size);
 if(arg==="quick-preview" && process.env.GLASS_CHECK){
   const pixels=await page.evaluate(()=>{
     const img=document.querySelector("img"),canvas=document.createElement("canvas");
     canvas.width=img.width;canvas.height=img.height;
     const ctx=canvas.getContext("2d");ctx.drawImage(img,0,0,img.width,img.height);
     return [[3,3],[90,83],[110,18]].map(([x,y])=>ctx.getImageData(x,y,1,1).data[3]);
   });
   assert.deepEqual(pixels.slice(0,2),[0,0],"transparent margins and gap");
   assert(pixels[2]>0&&pixels[2]<255,"translucent card");
 }
 if(arg==="quick-preview" && process.env.BLANK && !process.env.MULTI){
   assert.equal(calls[0],"SHOW DATABASES");
   assert.equal(size.height,88,"one card per connected profile");
 }
 if(process.env.MONGO_INPUT_CHECK && [4,7].includes(i)){
   assert.equal(size.height,280);
   const rows=await page.evaluate(()=>{
     const img=document.querySelector("img"),canvas=document.createElement("canvas");
     canvas.width=img.width; canvas.height=img.height;
     const ctx=canvas.getContext("2d");ctx.drawImage(img,0,0,img.width,img.height);
     return [24,69].map(y=>{
       const data=ctx.getImageData(30,y,190,19).data;
       let last=0;
       for(let j=0;j<data.length;j+=4)if(data[j]<190)last=Math.max(last,j/4%190);
       return last;
     });
   });
   assert(rows[0]>24 && rows[0]<65 && rows[1]>135,"collection and JSON hints need separate rows");
 }
 if(arg==="quick-editor")assert.deepEqual(size,{width:548,height:280});
 if(process.env.REPLACE_CHECK && ["sql-input","sql-next","enter","270,317"].includes(arg)){
   const lowerEditor=await page.screenshot({clip:{x:12,y:110,width:524,height:155}});
   if(arg==="sql-input")editorBase=lowerEditor;
   else {
     assert.equal(size.width,548);
     if(arg==="270,317") folded=!folded;
     assert.equal(size.height,folded?346:640,"drawer height");
     const alpha=await page.evaluate(()=>{
       const img=document.querySelector("img"),canvas=document.createElement("canvas");
       canvas.width=img.width;canvas.height=img.height;
       const ctx=canvas.getContext("2d");
       ctx.drawImage(img,0,0,canvas.width,canvas.height);
       return [275,285,295].map(y=>ctx.getImageData(274,y,1,1).data[3]);
     });
     assert.deepEqual(alpha,[255,0,255],"only the gap should be transparent");
     assert(editorBase.equals(lowerEditor),"drawer changed the editor geometry");
   }
 }
 }
 const bytes=await page.screenshot({path:".tools/ui"+i+".png"});assert.ok(bytes.length>5000);if(prev&&!["outside","outside-editor","native-esc","icon-off","icon-on","hidden","native-enter","native-text","menu-quick","menu-main","hotkey"].includes(arg))assert(!prev.equals(bytes));prev=bytes;
 if(process.env.MCP_INSTALL_CHECK){
   const step=i-1; // Connect before changing registration.
   assert.equal(fs.existsSync(".tools/OCE-mcp.sock"),step>=6 && step<14,"listener lifecycle at "+step);
   const root=require("node:path").resolve(".tools/sandbox/agents");
   const home=root+"/.codex",file=home+"/config.toml";
   const executable=require("node:path").resolve("target/debug/oce");
   const registered=f=>fs.existsSync(root+"/"+f) && !!JSON.parse(fs.readFileSync(root+"/"+f,"utf8")).mcpServers?.oce;
   const claude=".claude.json",agy=".gemini/config/mcp_config.json";
   const config=fs.readFileSync(file,"utf8");
   assert(!config.includes("oce-protected") && !config.includes("filesystem"));
   if(process.env.MCP_INSTALL_CHECK==="workspace"){
     assert(config.includes('sandbox_mode = "workspace-write"'));
     assert(config.includes('approval_policy = "on-request"'));
     assert(!config.includes("default_permissions"));
   }else{
     assert(config.includes('default_permissions = "team"'));
     assert(config.includes('extends = ":workspace"'));
   }
   for(const path of [".claude/settings.json",".gemini/antigravity-cli/settings.json"])
     assert(!fs.existsSync(root+"/"+path),path+" unexpectedly created");
   for(const agent of ["codex","claude","agy"])
     assert(!fs.existsSync(".tools/sandbox/guard-"+agent+".json"));
   if(step===6||step===9||step===11){
     const text=require("node:child_process").execFileSync("codex",["mcp","get","oce","--json"],{env:{...process.env,CODEX_HOME:home},encoding:"utf8"});
     const {transport}=JSON.parse(text);
     assert.equal(transport.command,executable);
     assert.deepEqual(transport.args,["--mcp"]);
   }
   if(step<=5||step===14)assert(!fs.existsSync(file)||!fs.readFileSync(file,"utf8").includes("mcp_servers.oce"));
   assert.equal(registered(claude),step>=6 && step<11);
   assert.equal(registered(agy),step>=6 && step<14);
   assert(!fs.existsSync(root+"/.config/opencode/opencode.json"));
   assert(!fs.existsSync(root+"/Library/Application Support/Code/User/mcp.json"));
 }
 if(process.env.COLUMN_CHECK && arg==="tab"){
   const metadata=calls.filter(q=>q.startsWith("DESCRIBE ")||q.includes("FROM information_schema.columns"));
   assert.equal(metadata.length,1);
   if(process.env.OCE_SCHEMA_FIXTURE)assert.match(metadata[0],/table_schema = 'public'\s+AND table_name = 'devices'/);
   else assert.equal(metadata[0],process.env.TD_CHECK?"DESCRIBE `devices`":"DESCRIBE `events`");
   assert(!calls.some(q=>q.startsWith("select *")),"completion must not execute the draft");
 }
 if(process.env.COLUMN_CHECK && (arg==="enter" || arg==="1135,78")){
   assert.equal(calls.at(-1).split("\n")[0],process.env.OCE_TEST_INPUT+(process.env.OCE_SCHEMA_FIXTURE?"ice_id":"me"));
 }
 if(process.env.TD_SAVE_CHECK && i===2){
   assert.equal(calls[0],"SELECT SERVER_VERSION()");
   assert.match(calls[1],/FROM information_schema.ins_stables/);
 }
 if(process.env.TD_CATALOG_CHECK){
   assert.equal(calls.length,[0,2,3,4][i]);
   if(i===1)assert.match(calls[1],/ins_stables .*ORDER BY stable_name LIMIT 201 OFFSET 0$/);
   if(i===3)assert.deepEqual(calls.slice(2).map(q=>q.match(/ins_tables .*ORDER BY table_name LIMIT 201 OFFSET (\d+)$/)?.[1]),["0","200"]);
 }
 if(process.env.MCP_CHECK)await require("./mcp.cjs")(i,calls,ports);
 if((process.env.PAGE_CHECK||process.env.MONGO_CHECK)&&i===2)assert.equal(calls.length,process.env.TD_CHECK?2:1,"opening a table must only create a tab");
 if(process.env.EDIT_CHECK && i>=3){
   if(i===10)await page.evaluate(()=>draw("move:1135,78"));
   const bg=await page.screenshot({clip:{x:86,y:620,width:80,height:42}});
   const row=await page.screenshot({clip:{x:360,y:429,width:650,height:25}});
   if(i===3){editBackground=bg;originalRow=row;}
   assert.equal(bg.equals(editBackground),![7,9].includes(i),"unexpected confirmation dialog at "+i);
   if(i===6){dirtyRow=row;assert(!originalRow.equals(row),"draft missing");}
   if(i===8)assert(dirtyRow.equals(row),"cancel discarded draft");
   if(i===10)assert(originalRow.equals(row),"refresh left draft");
   assert.equal(calls.length,i===10?3:2,"unexpected query at "+i);
   if(i===10)assert.equal(calls[1],calls[2],"refresh did not use current page query");
 }
 if(process.env.MONGO_CHECK && i>=3){
 const header=await page.screenshot({clip:{x:365,y:542,width:220,height:29}});
 if(i===3)mongoHeader=header;
 else assert.equal(header.equals(mongoHeader),[5,7].includes(i),"unexpected MongoDB expansion after "+arg);
 assert.equal(calls.length,2,"expansion should not query MongoDB again");
 }
 if(process.env.STABLE_SETTINGS && i>0){
 const areas=[{x:20,y:60,width:236,height:115},{x:20,y:557,width:236,height:89},{x:20,y:647,width:72,height:40},{x:20,y:688,width:236,height:43}];
 const layout=Buffer.concat(await Promise.all(areas.map(clip=>page.screenshot({clip}))));
 if(i===1)settingsLayout=layout;
 else assert(settingsLayout.equals(layout),"settings moved while recording: "+arg);
 }
 if(process.env.SHORTCUT_CHECK){
 const clip={x:10,y:524,width:546,height:256};
 await page.screenshot({path:".tools/setting"+i+".png",clip});
 const key=()=>JSON.parse(fs.readFileSync(".tools/sandbox/shortcut.json","utf8")).key;
 if(arg==="restart")assert.equal(key(),"K");
 if(arg==="129,666"||arg==="96,666")assert.equal(key(),"J");
 }
 if(process.env.QUICK_FAVORITES && i>0){
   assert.equal(calls.length,i===process.argv.length-2?2:1,"choosing a favorite must not execute it");
   if(calls.length===2){
     if(process.env.OCE_MONGO_FIXTURE)assert.equal(JSON.parse(calls[1]).filter,'{"active":true}');
     else assert.equal(calls[1],"SELECT 42 AS answer");
   }
 }
 if(process.env.GROUP_CHECK && (i===2 || i===4 || i===8)){
   const row=await page.screenshot({clip:{x:16,y:136,width:154,height:70}});
   if(i===2)groupRow=row;
   else assert(groupRow.equals(row),"folding or saving must preserve the live session");
 }
 if(process.env.CONNECT_CHECK){
 assert.equal(calls.length,[0,0,1,2,2][i],"unexpected connection request after "+arg);
 }
 if(process.env.STABLE && i>0){
 const crop=await page.screenshot({clip:{x:12,y:229,width:250,height:208}});
 if(i===1)sidebar=crop;
 if(i===2){assert(releaseRefresh);releaseRefresh();assert(sidebar.equals(crop),"search and directory moved or disappeared during refresh");}
 }
 console.log(i,arg,bytes.length);
 }
 if(process.env.GROUP_CHECK){
   assert.equal(calls.length,1,"folding or saving must not reconnect");
   const saved=JSON.parse(fs.readFileSync(".tools/sandbox/profiles.json","utf8"));
   assert.equal(saved.length,3);
   assert.equal(saved[0].name,"DevelopmentX");
 }
 if(process.env.SAVE_ONLY_CHECK){
   const saved=JSON.parse(fs.readFileSync(".tools/sandbox/profiles.json","utf8"));
   assert.equal(calls.length,0,"save only must not contact a database");
   assert.equal(saved.length,2);
   assert.equal(saved[1].engine,"Postgres");
   assert.equal(saved[1].host,"localhost");
 }
 if(process.env.NODE_CHECK==="paste"){
   const saved=JSON.parse(fs.readFileSync(".tools/sandbox/profiles.json","utf8")).find(p=>p.id!=="demo");
   assert(saved);
   assert.deepEqual(saved.cluster.extra,[{host:demo.host,port:demo.port}]);
   assert.deepEqual(calls,["SHOW DATABASES"]);
 }
 if(process.env.TEST_EXIT){
 await page.evaluate(()=>{document.onclick=e=>window.finish(e.clientX+","+e.clientY)});
 await page.exposeFunction("finish",value=>fs.writeFileSync(".tools/action",value));
 await page.mouse.click(743,441);
 for(let i=0;i<100&&app.exitCode===null;i++)await wait(100);
 assert.equal(app.exitCode,0);
 assert(fs.existsSync(".tools/sandbox/profiles.json"));
 }
 if(process.env.TEST_UNINSTALL){
 assert.equal(fs.existsSync(".tools/sandbox/profiles.json"),true);
 // Only the mirror build redirects both the data directory and app removal.
 await page.evaluate(()=>{document.onclick=e=>window.finish(e.clientX+","+e.clientY)});
 await page.exposeFunction("finish",value=>fs.writeFileSync(".tools/action",value));
 await page.mouse.click(745,466);
 for(let i=0;i<100&&app.exitCode===null;i++)await wait(100);
 assert.equal(app.exitCode,0);
 assert.equal(fs.existsSync(".tools/sandbox/profiles.json"),false);assert(!fs.existsSync(".tools/sandbox/theme"));assert(!fs.existsSync(".tools/sandbox/password.key"));assert(!fs.existsSync(".tools/sandbox/menu-hidden"));
 }
 if(process.env.AUTH){
 const data=fs.readFileSync(".tools/sandbox/profiles.json","utf8");
 assert(!data.includes(input));assert(!data.includes("invalid"));
 console.log("verified requests",auth);
 if(process.env.REMEMBER){
 const saved=JSON.parse(data)[0],remember=process.env.REMEMBER==="yes";
 assert.equal(saved.remember,remember);
 assert.equal(!!saved.encrypted,remember);
 if(remember)assert.equal(fs.statSync(".tools/sandbox/password.key").mode&0o777,0o600);
 }
 if(process.env.EXPECT)assert.equal(auth.map(Number).join(""),process.env.EXPECT);
 }
 if(process.env.PAGE_CHECK && !process.env.EDIT_CHECK && process.env.OCE_MONGO_FIXTURE){
 assert.deepEqual(calls.slice(1).map(q=>JSON.parse(q)),[0,200,0].map(skip=>({filter:"{}",skip,limit:201})));
 }else if(process.env.PAGE_CHECK && !process.env.EDIT_CHECK){
 assert.deepEqual(calls.slice(process.env.TD_CHECK?2:1).map(q=>q.match(/LIMIT 201 OFFSET (\d+)$/)?.[1]),["0","200","0"]);
 }
 if(process.env.FAVORITES_CHECK){
 const favorites=JSON.parse(fs.readFileSync(favoritesFile,"utf8"));
 assert.deepEqual(favorites.map(q=>q.name),["devices 副本","devices"]);
 for(const q of favorites){
 assert.deepEqual([q.connection,q.engine,q.database,q.collection,q.sql],["demo","MongoDB","app","devices","{}"]);
 }
 assert.deepEqual(calls,["",""],"opening a favorite should only load the catalog");
 }
 if(process.env.REPLACE_CHECK){
 assert.deepEqual(calls.filter(q=>q.includes("AS answer")),["SELECT 42 AS answer","SELECT 84 AS answer"]);
 const preview=process.argv.slice(2).indexOf("quick-preview")+1;
 assert(preview>0);
 assert(fs.readFileSync(".tools/ui"+preview+".png").equals(fs.readFileSync(".tools/ui"+(preview+2)+".png")),"hover should restore original card");
 }
 if(process.env.QUICK_CHECK)assert.equal(calls.filter(q=>q.toLowerCase().includes("select 42 as answer")).length,1);
 if(process.env.FIELDS_CHECK){
 assert.equal(calls.length,2);
 assert(calls[1].includes("SELECT\n    column_name,")&&calls[1].includes("\nFROM information_schema.columns\nWHERE table_schema = 'public'\n  AND table_name = 'devices'\nORDER BY ordinal_position"));
 }
 if(process.env.SCHEMA_CHECK)assert(calls.includes('SELECT *\nFROM "audit"."devices"\nLIMIT 201 OFFSET 0'));
 if(process.env.TD_SAVE_CHECK){
   assert.equal(calls.length,3,JSON.stringify(calls));
   assert.match(calls[2],/^SELECT 42 AS answer/);
   if(process.env.TD_SAVE_CHECK==="delay")releaseRefresh();
 }
 console.log(calls,targets);if(process.env.TARGETS)assert.equal(targets.map(x=>x??"-").join(","),process.env.TARGETS);if(process.env.CHECK)assert(calls.some(q=>q.startsWith("SELECT *\nFROM")&&q.endsWith("LIMIT 201 OFFSET 0"))); }finally{server.close();fs.writeFileSync(".tools/action","quit");await browser?.close();await wait(600);if(app.exitCode===null)app.kill();if(process.env.FAVORITES_CHECK||process.env.QUICK_FAVORITES)fs.rmSync(favoritesFile,{force:true})}
})().catch(e=>{console.error(e);process.exitCode=1})
