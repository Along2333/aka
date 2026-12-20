export function escapeSpot(s, manual=false) {
  const {winX:x,winY:y,winW:w,winH:h,workX:left,workW:width,railY:floor,foreground:f}=s;
  if(!manual && !f) return null;
  const [sx,sy,sw,sh]=s.screen;
  if(!manual && Math.abs(f[0]-sx)<=2 && Math.abs(f[1]-sy)<=2 && Math.abs(f[2]-sx-sw)<=2 && Math.abs(f[3]-sy-sh)<=2) return 'fullscreen';
  const score=(a,b)=>{
    const near=(p,r)=>p && Math.abs(p[0]-a-w/2)<w*r && Math.abs(p[1]-b-h*.68)<h*.38;
    const area=f?Math.max(0,Math.min(a+w*.8,f[2])-Math.max(a+w*.2,f[0]))*Math.max(0,Math.min(b+h,f[3])-Math.max(b+h*.32,f[1]))/(w*h):0;
    return area+(near(s.caret,.58)?3:0)+(near(s.cursor,.42)?1:0);
  };
  const right=left+Math.max(0,width-w);
  const options=[left,right].map(a=>({x:a,y:floor,cost:score(a,floor)}));
  if(manual) return Math.abs(left-x)>Math.abs(right-x)?options[0]:options[1];
  const best=options.sort((a,b)=>a.cost-b.cost)[0];
  return score(x,y)-best.cost>.09?best:null;
}
export function readingClock(now=()=>performance.now()){
  let left=0,start=null;
  return {
    set(ms){ left=ms;start=null; },
    pause(){if(start!==null)left=Math.max(1,left-now()+start);start=null;},
    resume(){if(left>0)start=now();return left;},
  };
}
