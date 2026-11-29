// Local design study. Distances in feet, angles from center toward right field.
const fence = [[-45,333],[-33,355],[-19,379],[-7,393],[4,396],[14,412],[20,385],[32,353],[45,318]];
const radians = a => a * Math.PI / 180;
function wall(a) {
  for (let i=1;i<fence.length;i++) {
    const [l,r]=fence[i-1], [h,s]=fence[i];
    if (a<=h) return r*s*Math.sin(radians(h-l))/(s*Math.sin(radians(h-a))+r*Math.sin(radians(a-l)));
  }
  throw Error('Outside fair sector');
}
function seedRandom(seed) {
  return () => {
    seed=(seed+0x6D2B79F5)>>>0;
    let t=Math.imul(seed^(seed>>>15),1|seed);
    t=(t+Math.imul(t^(t>>>7),61|t))^t;
    return ((t^(t>>>14))>>>0)/4294967296;
  };
}
function pt(a,d,z=0) {return {x:Math.sin(radians(a))*d,y:Math.cos(radians(a))*d,z};}
// Weights are design choices. Depth fractions refer to the fence at the sampled angle.
const families={
 '1B':[
  ['Grounder through a hole',38,'ground',[.005,.19],[.28,.67],'Through the infield; a glove cuts the ball off in the grass.'],
  ['Bunt down a line',4,'bunt',[.001,.045],[.045,.20],'The ball dies fair along a baseline and the batter beats the throw.'],
  ['Infield chopper',14,'ground',[.001,.25],[.14,.32],'A high hop delays the pickup. The batter beats the play at first.'],
  ['Soft flare',21,'drop',[.23,.61],[.31,.70],'The ball drops between the infield and the incoming outfielder.'],
  ['Clean outfield liner',20,'drop',[.42,.90],[.46,.98],'The outfielder fields the hop and makes a prompt return.'],
  ['Long single',3,'drop',[.66,1],[.68,1],'A deep ball is cut off or played back quickly. The batter holds at first.']
 ],
 '2B':[
  ['Drive through a gap',37,'drop',[.32,.86],[.69,1],'The first bounce splits the coverage and the ball rolls toward the track.'],
  ['Grounder down the line',24,'line',[.001,.34],[.65,.99],'The ball gets through just inside a baseline and runs toward a corner.'],
  ['Bounce into the seats',3,'award',[.78,.94],[1,1],'A fair bounce carries over the fence. Show only when the two-base award fits every committed runner destination.'],
  ['Off the wall',16,'wall',[1,1],[.75,.96],'The drive strikes below the yellow cap and rebounds toward the field.'],
  ['Liner over an outfielder',14,'drop',[.59,1],[.72,1],'The ball lands beyond the glove and has to be chased down.'],
  ['Pop falls untouched',6,'drop',[.15,.58],[.17,.69],'Two defenders converge late. The batter takes second before the return.']
 ],
 '3B':[
  ['Long chase in the alley',40,'drop',[.42,1],[.87,1],'The ball splits the coverage. The batter rounds second during the long retrieval.'],
  ['Drive past a diving glove',21,'drop',[.12,.77],[.79,1],'A diving fielder misses cleanly and the ball rolls behind the defense.'],
  ['Corner carom',23,'wall',[1,1],[.75,.96],'The wall kicks the ball away from the first glove. A cutoff relay follows.'],
  ['Grounder to the corner',16,'line',[.002,.30],[.87,1],'A fair grounder runs deep along a line. A long return gives the batter third.']
 ],
 HR:[
  ['Drive over the fence',62,'over',null,null,'The ball clears the wall on the fly, then fades beyond the stands.'],
  ['High fly into the seats',24,'high',null,null,'A higher arc lands farther back in the seating bowl.'],
  ['Just over the wall',9,'scrape',null,null,'The ball clears the top of the fence by a narrow visible margin.'],
  ['Deep drive beyond the seats',2,'deep',null,null,'A long drive carries beyond the seating bowl. Fade after it clears the stadium.'],
  ['Off the foul pole',2,'pole',null,null,'The fair fly strikes the pole above the wall.'],
  ['Inside the park',1,'inside',[.12,.89],[.85,1],'A drive gets past a diving glove. The return arrives after the runner scores.']
 ]
};
function sample(hit,seed,forced=-1) {
 const rnd=seedRandom(seed),between=(l,h)=>l+(h-l)*rnd();
 const choices=families[hit],draw=rnd()*choices.reduce((v,c)=>v+c[1],0);
 let sum=0; const index=forced>=0?forced:choices.findIndex(c=>(sum+=c[1])>draw);
 const [name,,type,land,field,description]=choices[index];
 // Every ordinary family retains broad support. Lanes and gaps bias the frequent shapes.
 let a=between(-45,45);
 if(type==='line'&&rnd()<.91)a=(rnd()<.5?-1:1)*between(36,45);
 if(hit==='3B'&&type==='drop'&&rnd()<.52)a=(rnd()<.28?-1:1)*between(10,31);
 if(type==='bunt')a=(rnd()<.5?-1:1)*between(35,45);
 if(type==='pole')a=rnd()<.5?-45:45;
 const W=wall(a),start=pt(0,0,3),points=[start],marks=[];
 function leg(p,q,lift,steps=24) {
   for(let j=1;j<=steps;j++) {
     const u=j/steps;
     points.push({x:p.x+(q.x-p.x)*u,y:p.y+(q.y-p.y)*u,z:p.z+(q.z-p.z)*u+4*lift*u*(1-u)});
   }
 }
 function mark(label,p){marks.push({label,p})}
 if(['over','high','scrape','pole','deep'].includes(type)) {
   const height=type==='high'?between(83,121):type==='scrape'?between(39,62):between(50,90);
   const clearance=type==='scrape'?between(.6,4):type==='pole'?between(2,36):between(6,32);
   const z=10.6+clearance;
   const u=((4*height-3)+Math.sqrt((4*height-3)**2-16*height*(z-3)))/(8*height);
   const reach=type==='deep'?between(465,520):W/u;
   const fraction=W/reach, cross=pt(a,W,3*(1-fraction)+4*height*fraction*(1-fraction)),end=pt(a,reach,0);
   if(type==='pole'){leg(start,cross,height*fraction*fraction);mark('Pole',cross)}
   else {leg(start,end,height);mark('Fence crossing',cross);mark('Projected landing',end)}
   return {hit,name,description,type,a,W,clearance:cross.z-10.6,points,marks};
 }
 const first=pt(a,W*between(...land),type==='wall'?between(1,10.1):.12);
 if(type==='award'){
   leg(start,first,between(18,42));mark('First bounce',first);
   const f=Math.hypot(first.x,first.y),exit=pt(a,W,between(11.2,16)),end=pt(a,W+(W-f)*.35,3);
   leg(first,exit,between(4,8));mark('Fence crossing',exit);leg(exit,end,0);mark('In stands',end);
   return {hit,name,description,type,a,W,points,marks};
 }
 const firstD=Math.hypot(first.x,first.y);
 const section=fence.findIndex((p,i)=>i>0 && a<=p[0]);
 const angle2=Math.max(fence[section-1][0],Math.min(fence[section][0],a+between(-5,5)));
 const recoveryFraction=between(...field);
 const depth=type==='wall'?recoveryFraction:Math.min(.999,Math.max(firstD/W+.014,recoveryFraction));
 const driftsFoul=type==='line'&&Math.abs(a)>43&&rnd()<.5;
 const pickup=driftsFoul?pt(Math.sign(a)*between(45.15,46),wall(45*Math.sign(a))*Math.min(.94,depth),1):pt(angle2,wall(angle2)*depth,1);
 const height=['line','ground','bunt'].includes(type)?between(.3,2.2):type==='wall'?between(13,38):between(.045,.16)*firstD;
 leg(start,first,height);mark(type==='wall'?'Wall contact':'First bounce',first);
 // Diminishing hops between the first contact and the glove.
 let last=first;
 if(driftsFoul){const pastBag=pt(a,Math.max(firstD+1,96),.12);leg(last,pastBag,1.5);last=pastBag}
 const rollStart=last;
 for(let j=1;j<=3;j++){let u=j/3;const q={x:rollStart.x+(pickup.x-rollStart.x)*u,y:rollStart.y+(pickup.y-rollStart.y)*u,z:j===3?1:.12};leg(last,q,(type==='wall'?6:3.2)/j,9);last=q}
 mark(driftsFoul?'Pickup in foul ground':'Pickup',pickup);
 const shallow=hit==='1B'&&Math.hypot(pickup.x,pickup.y)<115;
 const back=shallow?pt(45,90,3):pt(between(-18,18),between(100,155),4);
 leg(pickup,back,between(4,13));mark(shallow?'Throw to first':'Cutoff',back);
 return {hit,name,description,type,a,W,points,marks};
}
