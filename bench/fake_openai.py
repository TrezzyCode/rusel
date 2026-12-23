#!/usr/bin/env python3
"""Stand-in for services that speak OpenAI's formats, strict about what the real ones turn down.
/chat/v4 is Chat Completions, /resp/v1 is Responses, /older is Anthropic's format with only the older
way to ask for thinking (model older-strict knows no output_config either); keys: sk-good, sk-broke (no money).
Usage: fake_openai.py <port> <folder with in.txt> [log of requests]"""
import json, sys, time
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
PORT, DIR = int(sys.argv[1]), sys.argv[2]
LOG = open(sys.argv[3], 'a', buffering=1) if len(sys.argv) > 3 else None
import re
def said(m):
    c=m['content']; c=c if isinstance(c,str) else '\n'.join(x.get('text','') for x in c)
    return re.sub(r'<system-reminder>.*?</system-reminder>','',c,flags=re.S).strip()
def script(last_user,results,tools):
    "what the model does: (thinking,text,[calls])"
    u=last_user
    if 'fixture-tools' in u or results:
        n=len(results)
        if n==0: return '要先看看文件。','我来看一下。',[('Bash',{'command':'echo hello-from-bash','description':'say'}),('Read',{'file_path':DIR + '/in.txt'})]
        if n==2: return '写结果。','',[('Write',{'file_path':DIR + '/out.txt','content':'第一行\n"quoted" \\ done\n'})]
        return '','都做完了：'+' | '.join(r[:60] for r in results),[]
    return '想一想','你好，这是替身模型。'+('有工具' if tools else '没工具'),[]
class H(BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(s,*a): pass
    def js(s,c,v):
        b=json.dumps(v).encode(); s.send_response(c); s.send_header('Content-Type','application/json'); s.send_header('Content-Length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def err(s,c,m,code=None): s.js(c,{'error':{'message':m,'type':'invalid_request_error','code':code}})
    def auth(s):
        k=s.headers.get('Authorization','')
        if k=='Bearer sk-broke': s.err(429,'You exceeded your current quota','insufficient_quota'); return False
        if k!='Bearer sk-good': s.err(401,'Incorrect API key provided: '+k[7:]); return False
        return True
    def do_GET(s):
        if not s.auth(): return
        if s.path.startswith('/older/') and s.path.endswith('/models'): return s.js(200,{'data':[{'id':'older-one'},{'id':'older-strict'}]})
        if s.path.endswith('/models'): return s.js(200,{'object':'list','data':[{'id':'whisper-1'},{'id':'gpt-small','context_length':64000},{'id':'gpt-big'}]})
        s.err(404,'Unknown request URL')
    def do_POST(s):
        v=json.loads(s.rfile.read(int(s.headers['Content-Length'])))
        if LOG: LOG.write(json.dumps({'path':s.path,'body':v},ensure_ascii=False)+'\n')
        if not s.auth(): return
        if s.path=='/chat/v4/chat/completions': return s.chat(v)
        if s.path=='/resp/v1/responses': return s.resp(v)
        if s.path.split('?')[0]=='/older/v1/messages': return s.older(v)
        s.err(404,'Invalid URL (POST %s)'%s.path)
    def begin(s):
        s.send_response(200); s.send_header('Content-Type','text/event-stream'); s.send_header('Transfer-Encoding','chunked'); s.end_headers()
    def raw(s,t):
        b=t.encode(); s.wfile.write(b'%x\r\n%s\r\n'%(len(b),b)); s.wfile.flush()
    def end(s): s.wfile.write(b'0\r\n\r\n')
    def older(s,v):
        th=v.get('thinking')
        if th and th.get('type') not in ('enabled','disabled'): return s.err(400,'field Thinking.Type invalid, should be one of: enabled, disabled')
        if th and th['type']=='enabled' and not 1024<=th.get('budget_tokens',0)<v['max_tokens']: return s.err(400,'budget')
        if v['model']=='older-strict' and 'output_config' in v: return s.err(400,'unknown field OutputConfig')
        def parts(m): return [{'type':'text','text':m['content']}] if isinstance(m['content'],str) else m['content']
        ms=v['messages']; mine=lambda m: said({'content':[x for x in parts(m) if x['type']=='text']})
        last=max((i for i,m in enumerate(ms) if m['role']=='user' and mine(m)),default=0)
        res=[str(x.get('content'))[:80] for m in ms[last:] for x in parts(m) if x['type']=='tool_result']
        think,tx,cs=script(mine(ms[last]),res,v.get('tools'))
        if not v.get('stream'): return s.js(200,{'id':'m','type':'message','role':'assistant','model':v['model'],'content':[{'type':'text','text':tx}],'stop_reason':'end_turn','stop_sequence':None,'usage':{'input_tokens':1,'output_tokens':1}})
        s.begin()
        def e(t,**k): s.raw('event: %s\ndata: %s\n\n'%(t,json.dumps({'type':t,**k},ensure_ascii=False)))
        e('message_start',message={'id':'msg_%d'%time.time_ns(),'type':'message','role':'assistant','model':v['model'],'content':[],'stop_reason':None,'stop_sequence':None,'usage':{'input_tokens':900,'output_tokens':1}})
        if 'cut-off' in mine(ms[last]): s.close_connection=True; return
        o=0
        def block(b,d):
            nonlocal o
            e('content_block_start',index=o,content_block=b)
            for x in d: e('content_block_delta',index=o,delta=x)
            e('content_block_stop',index=o); o+=1
        if think and th and th['type']=='enabled': block({'type':'thinking','thinking':'','signature':''},[{'type':'thinking_delta','thinking':think},{'type':'signature_delta','signature':'sig'}])
        if tx: block({'type':'text','text':''},[{'type':'text_delta','text':c} for c in tx])
        for i,(n,a) in enumerate(cs): block({'type':'tool_use','id':'toolu_%d_%s'%(len(res)+i,n),'name':n,'input':{}},[{'type':'input_json_delta','partial_json':json.dumps(a,ensure_ascii=False)}])
        e('message_delta',delta={'stop_reason':'tool_use' if cs else 'end_turn','stop_sequence':None},usage={'output_tokens':30}); e('message_stop'); s.end()
    def chat(s,v):
        if 'max_tokens' in v: return s.err(400,"Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.")
        if v['model'] not in('gpt-small','gpt-big'): return s.err(404,'The model `%s` does not exist'%v['model'])
        want=set()
        for i,m in enumerate(v['messages']):
            r=m['role']
            if want and r!='tool': return s.err(400,"tool_calls must be followed by tool messages: %s"%want)
            if r=='tool':
                if m['tool_call_id'] not in want: return s.err(400,'stray tool message')
                want.discard(m['tool_call_id']); assert isinstance(m['content'],str)
            if r=='assistant':
                want={c['id'] for c in m.get('tool_calls',[])}
                if v.get('tools') and 'reasoning_content' not in m and want: return s.err(400,'The `reasoning_content` in the thinking mode must be passed back to the API.')
            if r=='system' and i: return s.err(400,'system must be first')
        ms=v['messages']; last=max((i for i,m in enumerate(ms) if m['role']=='user' and said(m)),default=0)
        res=[m['content'] for m in ms[last:] if m['role']=='tool']; us=said(ms[last])
        th,tx,calls=script(us,res,v.get('tools'))
        if 'too-long' in us and len(ms)>8: return s.err(400,"This model's maximum context length is 128000 tokens. Please reduce the length of the messages.",'context_length_exceeded')
        s.begin()
        def d(x,fin=None): s.raw('data: '+json.dumps({'id':'c','object':'chat.completion.chunk','choices':[{'index':0,'delta':x,'finish_reason':fin}]},ensure_ascii=False)+'\n\n')
        d({'role':'assistant','content':''})
        for c in th: d({'reasoning_content':c})
        if 'cut-off' in us: d({'content':'半句'}); s.end(); return
        if us=='slow': time.sleep(10)
        for c in tx: d({'content':c}); time.sleep(.01)
        for i,(n,a) in enumerate(calls): d({'tool_calls':[{'index':i,'id':'functions.%s:%d'%(n,i+len(res)),'type':'function','function':{'name':n,'arguments':''}}]})
        parts=[json.dumps(a,ensure_ascii=False) for _,a in calls]
        for k in range(0,max(map(len,parts),default=0),7):
            for i,p in enumerate(parts):
                if p[k:k+7]: d({'tool_calls':[{'index':i,'function':{'arguments':p[k:k+7]}}]})
        d({},'tool_calls' if calls else 'stop')
        s.raw('data: '+json.dumps({'choices':[],'usage':{'prompt_tokens':1000,'completion_tokens':50,'prompt_tokens_details':{'cached_tokens':800}}})+'\n\ndata: [DONE]\n\n'); s.end()
    def resp(s,v):
        for k in ('messages','max_tokens','stream_options'):
            if k in v: return s.err(400,'Unknown parameter: '+k)
        if v['model'] not in('gpt-small','gpt-big'): return s.err(404,'The model `%s` does not exist'%v['model'])
        if v.get('reasoning',{}).get('summary'): return s.err(400,'Your organization must be verified to generate reasoning summaries.') if v['model']=='gpt-small' else s.go(v)
        s.go(v)
    def go(s,v):
        inp=v['input']; calls={i['call_id'] for i in inp if i.get('type')=='function_call'}; outs={i['call_id'] for i in inp if i.get('type')=='function_call_output'}
        if calls!=outs: return s.err(400,'No tool output found for function call %s'%(calls^outs))
        for k,i in enumerate(inp):
            if v['model']=='gpt-small' and i.get('type')=='function_call' and not any(x.get('type')=='reasoning' and x.get('encrypted_content')=='ENC==' for x in inp[:k]): return s.err(400,"function_call was provided without its required 'reasoning' item")
        for t in v.get('tools',[]): assert t['type']=='function' and t['strict'] is False and t['parameters']['type']=='object'
        last=max((i for i,m in enumerate(inp) if m.get('role')=='user' and said(m)),default=0)
        def txt(o): return o if isinstance(o,str) else str(o)[:80]
        res=[txt(m['output']) for m in inp[last:] if m.get('type')=='function_call_output']
        th,tx,cs=script(said(inp[last]),res,v.get('tools'))
        s.begin()
        def e(t,**k): s.raw('event: %s\ndata: %s\n\n'%(t,json.dumps({'type':t,**k},ensure_ascii=False)))
        e('response.created',response={'id':'r'})
        if 'fail-late' in said(inp[last]): e('response.failed',response={'error':{'code':'server_error','message':'The server had an error'}}); s.end(); return
        o=0
        if th or cs:
            e('response.output_item.added',output_index=o,item={'type':'reasoning','id':'rs_1'})
            if v.get('reasoning',{}).get('summary'):
                e('response.reasoning_summary_part.added',output_index=o)
                for c in th: e('response.reasoning_summary_text.delta',delta=c)
            e('response.output_item.done',output_index=o,item={'type':'reasoning','id':'rs_1','summary':[],'encrypted_content':'ENC=='}); o+=1
        if tx:
            e('response.output_item.added',output_index=o,item={'type':'message'})
            for c in tx: e('response.output_text.delta',delta=c)
            e('response.output_item.done',output_index=o,item={'type':'message'}); o+=1
        for i,(n,a) in enumerate(cs):
            j=json.dumps(a,ensure_ascii=False); e('response.function_call_arguments.delta',delta=j)
            e('response.output_item.done',output_index=o,item={'type':'function_call','call_id':'call_%d_%s'%(len(res)+i,n),'name':n,'arguments':j}); o+=1
        e('response.completed',response={'usage':{'input_tokens':1200,'input_tokens_details':{'cached_tokens':200},'output_tokens':60}}); s.end()
ThreadingHTTPServer(('127.0.0.1', PORT),H).serve_forever()
