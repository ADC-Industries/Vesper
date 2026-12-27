# A made-up show for E1 and E3: make_show.py FOLDER SCREENS SONGS FPS. 1080p screens with an IDN
# output each, songs of 21 slides, a looping 1080p60 video whose frame n shows n as blocks.
# (Needs the ffmpeg program. FOLDER must be new.)
import json,os,sys,uuid,subprocess
D,SCR,SONGS=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); u=lambda:str(uuid.uuid4())
def put(s,k,v,i=None):
    d=f'{D}/{s}/{k}'; os.makedirs(d,exist_ok=True); open(f"{d}/{v['id']}.json",'w').write(json.dumps(v))
os.makedirs(D+'/media',exist_ok=True)
subprocess.check_call(['ffmpeg','-hide_banner','-loglevel','error','-y','-f','lavfi','-i',"color=c=gray:s=192x108:r=60,format=yuv420p,geq=lum='if(lt(Y,27),if(bitand(N,pow(2,11-floor(X/16))),235,16),126)':cb=128:cr=128,scale=1920:1080:flags=neighbor",'-frames:v','4080','-c:v','libx264','-preset','ultrafast','-g','60','-pix_fmt','yuv420p','-colorspace','bt709',D+'/media/count.mp4'])
a=u(); put('portable','mediaAsset',{'id':a,'name':'Counter','kind':'video','location':{'type':'managed','sha256':'count','extension':'mp4'}})
for i in range(SCR):
    s=u(); put('portable','screen',{'id':s,'name':f'Screen {i}','sortKey':str(i),'size':{'width':1920.0,'height':1080.0},'frameRate':{'num':int(sys.argv[4]),'den':1}})
    put('machine','outputBinding',{'id':u(),'name':f'Out {i}','screen':s,'transport':{'type':'idn','sourceName':f'P3 Screen {i}'}})
items=[]
for n in range(SONGS):
    secs=[]
    for p in range(7):
        sl=[]
        for k in range(3):
            act=[{'id':u(),'enabled':True,'kind':{'type':'media','asset':a,'layer':'background','playback':{'repeat':{'type':'loop'}}}}] if p+k==0 else []
            sl.append({'id':u(),'elements':[{'id':u(),'name':'Lyrics','bounds':{'x':60.0,'y':500.0,'width':1800.0,'height':500.0},'kind':{'type':'text','text':{'paragraphs':[{'runs':[{'text':f'A made-up line of slide {k}'}]},{'runs':[{'text':f'in part {p} of song {n}'}]}],'defaultStyle':{'fontFamily':'DejaVu Sans','size':110.0,'color':{'r':1.0,'g':1.0,'b':1.0,'a':1.0}}}}}],'actions':act})
        secs.append({'id':u(),'name':f'Part {p}','slides':sl})
    i=u(); put('portable','presentation',{'id':i,'name':f'Song {n:04}','canvasSize':{'width':1920.0,'height':1080.0},'sections':secs})
    if n<12: items.append({'id':u(),'enabled':True,'kind':{'type':'presentation','presentation':{'id':i}}})
    if n==0: open(D+'/first.txt','w').write(i)
put('portable','playlistNode',{'id':u(),'name':'Sunday','kind':{'type':'playlist','purpose':'service','items':items}})
