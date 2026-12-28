import json,os,subprocess,sys,time,urllib.request,urllib.error,pathlib
from playwright.sync_api import sync_playwright
KIND,IMAGE=sys.argv[1],sys.argv[2]; DOOR='ghcr.io/lemonfiber/door@sha256:4ff6d9b0f1bcceeb28f8b8d5436b4a3f70949b3cf33a0ede2670ed447534601b'
PW='Probe-owner-1'; KEY='probe-door-key'; BAD=[]; AUTH='MediaBrowser Client="probe", Device="probe", DeviceId="probe", Version="1.0"'
def sh(*a,ok=True):
    r=subprocess.run(a,capture_output=True,text=True)
    if ok and r.returncode: raise SystemExit(f'{a}: {r.stderr[-900:]}')
    return r.stdout.strip()
def held(what,ok,why=''):
    print(('HELD  ' if ok else 'BROKEN'),what,'' if ok else str(why)[:400],flush=True)
    if not ok: BAD.append(what)
def call(base,m,p,body=None,**h):
    q=urllib.request.Request(base+p,method=m,data=None if body is None else json.dumps(body).encode(),headers={'Content-Type':'application/json',**{k.replace('_','-'):v for k,v in h.items()}})
    if m=='POST' and body is None: q.data=b''
    try:
        with urllib.request.urlopen(q,timeout=30) as r: return r.status,r.read().decode('utf8','replace')
    except urllib.error.HTTPError as e: return e.code,e.read().decode('utf8','replace')
    except Exception as e: return 0,str(e)
sh('docker','network','create','probe'); sh('docker','run','-d','--name','server','--network','probe','-p','127.0.0.1:18096:8096',IMAGE)
S='http://127.0.0.1:18096'; D='http://127.0.0.1:28096'; C='http://127.0.0.1:28081'
for _ in range(150):
    if call(S,'GET','/Startup/User')[0]==200: break
    time.sleep(1)
conf=pathlib.Path('/tmp/doorconf'); conf.mkdir(); state=pathlib.Path('/tmp/doorstate'); state.mkdir(); state.chmod(0o777)
sh('openssl','req','-x509','-newkey','ec','-pkeyopt','ec_paramgen_curve:prime256v1','-nodes','-days','3','-subj','/CN=door','-keyout',str(conf/'key.pem'),'-out',str(conf/'certificate.pem')); (conf/'lemonfiber.key').write_text(KEY); [f.chmod(0o644) for f in conf.iterdir()]
sh('docker','run','-d','--name','door','--network','probe','-v',f'{conf}:/config:ro','-v',f'{state}:/state','-p','127.0.0.1:28096:8096','-p','127.0.0.1:28081:8081',DOOR)
time.sleep(4); print(sh('docker','ps','-a','--format','{{.Names}} {{.Status}}'))
held('before it holds a guard the door lets nothing through',call(D,'GET','/Startup/User')[0]==503)
text=pathlib.Path('conformance/media.serve@1/declared-answers.json').read_text(); answer=json.loads(text)
def find(x):
    if isinstance(x,dict):
        if 'refused' in x and 'live' in x: return x
        for v in x.values():
            f=find(v)
            if f: return f
declared=find(answer); assert declared,'no declaration'
def guard(declared):
    r=call(C,'POST','/lemonfiber/stream.guard/v1/guard',{'guarded':{'declared':declared,'upstream':'http://server:8096','adapter':'http://server:8096','proxy':'172.31.255.254','pass':'http://server:8096'}},Authorization=f'Bearer {KEY}'); print('guard',r[0],r[1][:300]); return r[0] in(200,204)
ROADS=[('GET','/Startup/User'),('POST','/Startup/User'),('GET','/startup/configuration'),('POST','/emby/Startup/Complete'),('GET','/MediaBrowser/STARTUP/FirstUser'),('GET','/Startup'),('GET','/%53tartup/User'),('GET','//Startup/User'),('GET','/web/../Startup/User')]
def stranger(): return {f'{m} {p}':call(D,m,p,{'Name':'stranger','Password':'stranger-1'} if m=='POST' else None)[0] for m,p in ROADS}
before=dict(declared,refused=[r for r in declared['refused'] if 'Startup' not in r]); held('the door takes the declaration as it was',guard(before))
r=call(D,'GET','/Startup/User')[0]; held('CONTROL: as it was, a stranger reaches the first setup',r==200,r)
held('the door takes the declaration as it is now',guard(declared))
got=stranger(); print('before setup',got); held('BEFORE SETUP a stranger is refused on every road',all(400<=s<500 for s in got.values()),got)
held('and what was there stays reachable',call(D,'GET','/System/Info/Public')[0]==200)
u=json.loads(call(S,'GET','/Startup/User')[1]); print('first user',{k:v for k,v in u.items() if k!='Password'}); held('nobody was made administrator',u.get('Name')!='stranger',u)
held('lemonfiber sets it up past the door',call(S,'POST','/Startup/User',{'Name':'operator','Password':PW})[0]<300 and call(S,'POST','/Startup/Complete')[0]<300)
got=stranger(); print('after setup',got); held('AFTER SETUP a stranger is refused on every road',all(400<=s<500 for s in got.values()),got)
r=call(D,'POST','/Users/AuthenticateByName',{'Username':'operator','Pw':PW},X_Emby_Authorization=AUTH); held('somebody signs in through the door',r[0]==200,r)
asked=[]
with sync_playwright() as p:
    b=p.chromium.launch(); page=b.new_page(); page.on('response',lambda r: asked.append((r.status,r.url.split('?')[0].replace(D,''))) )
    page.goto(D+'/web/index.html',wait_until='domcontentloaded',timeout=90000)
    try:
        name=page.locator('#txtManualName:visible, .txtUserName:visible, input[type=text]:visible').first; manual=page.locator('.btnManual:visible, button:has-text("Manual"):visible, :text("Manual Login"):visible').first
        for _ in range(60):
            if name.count() and name.is_visible(): break
            if manual.count() and manual.is_visible(): manual.click()
            page.wait_for_timeout(1000)
        name.fill('operator'); page.locator('input[type=password]:visible, #txtManualPassword:visible').first.fill(PW); page.keyboard.press('Enter')
        for _ in range(45):
            if any('AuthenticateByName' in u.lower() or 'authenticatebyname' in u.lower() for s,u in asked if s==200): break
            page.wait_for_timeout(1000)
        page.wait_for_timeout(6000)
    except Exception as e: print('page:',str(e)[:600])
    page.screenshot(path='page.png',full_page=True); print('address',page.url,'title',page.title()); shown=page.inner_text('body')[:300]; print('shows',repr(shown)); url=page.url; b.close()
sign=[(s,u) for s,u in asked if 'authenticatebyname' in u.lower()]; held('the web page signs somebody in through the door',any(s==200 for s,_ in sign),sign or asked[-15:])
held('and gets past the sign-in page','login' not in url.lower() and 'startup' not in url.lower(),url)
first=[(s,u) for s,u in asked if 'startup/' in u.lower() and '/web/' not in u.lower()]; print('what the page itself asked of the first setup:',first); refused=[(s,u) for s,u in asked if s>=400]; print('what was refused to the page:',refused)
print('BROKEN:',BAD); sys.exit(1 if BAD else 0)
