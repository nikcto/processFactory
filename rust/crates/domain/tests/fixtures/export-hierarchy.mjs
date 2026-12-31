// Regenerate from the original application with Node 24 --experimental-transform-types.
import {registerHooks} from 'node:module';
import {existsSync,writeFileSync} from 'node:fs';
registerHooks({resolve(specifier,ctx,next) {
  if (specifier.startsWith('.') && existsSync(new URL(specifier+'.ts',ctx.parentURL))) return next(specifier+'.ts',ctx);
  return next(specifier,ctx);
}});
const {prepareHierarchyCommand} = await import('../../../../../frontend/src/hierarchy/commands.ts');
const {projectHierarchy} = await import('../../../../../frontend/src/hierarchy/projection.ts');
const container = (id,memberEntityIds,parentContainerId=null)=>({id,title:id,memberEntityIds,parentContainerId});
const edge = (id,from,to)=>({id,from,to});
const step = (stepNo,dependsOnStepIds)=>({id:'s'+stepNo,kind:'step',stepNo,stationGroupId:'a',dependsOnStepIds});
const sheet={
  groups:['a','b','c','d'].map(id=>({id})),
  nodes:[{id:'ref',kind:'ref'},{id:'wh',kind:'warehouse'},step(4,['s1','s2','s1']),step(2),step(1),step(3,[])],
  edges:[edge('反','wh','a'),edge('🛠','a','b'),edge('\ue001','a','b'),edge('bc','b','c'),edge('ca','c','a'),edge('cd','c','d'),edge('ref-a','ref','a')],
  stickies:[{id:'note'}],
  hierarchy:{containers:[container('P',[]),container('C',[],'P'),container('D',['a','c'],'C'),container('R',['d'])]},
};
const projections=[];
const commands=[];
const project=(focus,patch={})=>projections.push({focus,patch,expected:projectHierarchy({...sheet,...patch},focus)});
const plan=(intent,confirmed,patch={})=>commands.push({intent,confirmed,patch,expected:prepareHierarchyCommand({...sheet,...patch},intent,confirmed)});
const group={kind:'group',groupId:'a'};
for(const focus of [{kind:'sheet'},group,null,{kind:'group',groupId:'  '},...['P','C','D','missing'].map(containerId=>({kind:'container',containerId}))]) project(focus);
project(group,{hierarchy:null});
project(group,{nodes:[step(1),step(2,['s1',1,'unknown']),step(3,false),step(4,null)]});
project(group,{edges:[edge('x','ref','missing'),edge('z','wh','s1'),edge('y','a','a')]});
const move={kind:'replace_membership',containerId:'R',memberEntityIds:['d','c','a']};
for(const confirmed of [undefined,[],['P','D','C'],['C','D'],['P','P'],null,[1]]) plan(move,confirmed);
for(const memberEntityIds of [['c','a'],['a','a'],['d','ref'],['unknown'],[null],[],true]) plan({...move,containerId:'D',memberEntityIds});
for(const parentContainerId of ['C','D','R',null,'missing']) plan({kind:'reparent',containerId:'C',parentContainerId});
for(const id of ['note','ref','R','N']) plan({kind:'create',id,title:'  🔧  ',parentContainerId:'D',memberEntityIds:['b','a']});
plan({kind:'create',id:'N',title:'x',memberEntityIds:[]});
plan({kind:'rename',containerId:'P',title:'Процесс'});
plan({kind:'rename',containerId:'P',title:'P'},['P']);
plan({kind:'rename',containerId:'P',title:' ',unknown:1});
plan({kind:'dissolve',containerId:'D'},['D']);
plan({kind:'dissolve',containerId:'C'});
plan({kind:'dissolve',containerId:'P'},['P'],{hierarchy:{containers:[container('P',['a'])]}});
plan(null,undefined,{hierarchy:null});
plan(null);
writeFileSync(new URL('./hierarchy.json',import.meta.url),JSON.stringify({sheet,projections,commands},null,2)+'\n');
console.log(projections.length,'projections,',commands.length,'commands');
