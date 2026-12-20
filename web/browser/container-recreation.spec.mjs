import { test, expect } from '@playwright/test';
import { withFieldHost } from './field-host.mjs';
import { workspaceClient } from './workspace-client.mjs';

const field=(name,value)=>({name,value:{oneofKind:'text',text:value}});

function report(m, instance, observedAt) {
  const runtime=`docker/${'d'.repeat(64)}`;
  const id=instance.repeat(64);
  const workload=`${runtime}/workload/${id}`;
  return m.HostReport.create({version:1,platform:'linux',sourceBasis:'a'.repeat(64),bootBasis:'b'.repeat(64),observedAt,
    coverage:[{module:'docker',status:'verified',detail:'Selected local runtime'}],findings:[
      {key:'hardware',kind:m.AssetKind.DEVICE,fields:[field('name','Local host')]},
      {key:'installation',kind:m.AssetKind.SOFTWARE_INSTALLATION,parent:'hardware',fields:[field('name','Linux')]},
      {key:runtime,kind:m.AssetKind.SOFTWARE_INSTALLATION,parent:'installation',fields:[field('name','Docker runtime'),field('installation_kind','INSTALLATION_KIND_CONTAINER_RUNTIME')]},
      {key:workload,kind:m.AssetKind.WORKLOAD,parent:runtime,fields:[field('name',`worker-${instance}`),field('workload_kind','WORKLOAD_KIND_COMPOSE'),field('compose_project','project'),field('compose_service','worker')]},
      {key:`${runtime}/container/${id}`,kind:m.AssetKind.CONTAINER,parent:workload,runtime,fields:[field('name',`worker-${instance}`),field('runtime_object_id',id),field('runtime_lifetime',String(observedAt))]},
    ]});
}

for(const width of [1440,390]) test(`review discovery recreation at ${width}px`,async({page})=>{
  await withFieldHost(async url=>{
    const {m,rpc}=await workspaceClient(url);
    const first=report(m,'a',100n);
    const preview=await rpc({oneofKind:'hostImport',hostImport:m.HostImport.create({source:'Local observations',report:first,selection:first.findings.map(item=>({key:item.key}))})});
    const accepted=await rpc({oneofKind:'hostImport',hostImport:m.HostImport.create({preview:preview.preview.id})});
    const [host,,,workload,old]=accepted.mutation.targets;
    const second=report(m,'b',200n);
    const sources=await rpc({oneofKind:'hostSources',hostSources:m.HostSources.create({host,report:second})});
    const source=sources.hostSourceOptions.sources[0];
    const refresh=await rpc({oneofKind:'hostImport',hostImport:m.HostImport.create({report:second,refresh:{host,sourceRef:source.reference},selection:source.matches})});
    await rpc({oneofKind:'hostImport',hostImport:m.HostImport.create({preview:refresh.preview.id})});
    const containers=()=>rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],columns:['name','lifecycle','runtime_object_id'],limit:25})});
    expect((await containers()).page.total).toBe(1n);
    const pending=(await rpc({oneofKind:'containerRecreations',containerRecreations:m.ContainerRecreationQuery.create()},workload)).containerRecreationPage;
    expect(pending.candidates).toHaveLength(1);
    const [former]=pending.candidates[0].associations[0].formerInstances;
    expect(former.target).toEqual(old);
    expect(former.fields.find(field=>field.name==='name')?.value.text).toBe('worker-a');
    await page.setViewportSize({width,height:900});
    await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
    await expect(page.getByRole('region',{name:'Resource details'}).getByRole('heading',{name:'worker-a',exact:true})).toBeVisible();
    await page.getByRole('button',{name:'Changes to clarify',exact:true}).press('Enter');
    const dialog=page.getByRole('dialog',{name:'Discovered container changes'});
    await dialog.getByRole('button',{name:'Possible recreation: worker-b',exact:true}).click();
    await expect(dialog.getByRole('radio',{name:'Leave all unchanged'})).toBeChecked();
    await expect(dialog.getByRole('radio',{name:'worker-a',exact:true})).toBeChecked();
    await expect(dialog.getByRole('radio',{name:'Record worker-a as retired'})).toBeVisible();
    await dialog.getByRole('button',{name:'Leave for later'}).click();
    await dialog.getByRole('button',{name:'Possible recreation: worker-b',exact:true}).click();
    if(width===1440)await dialog.getByRole('radio',{name:'Record worker-a as retired'}).check();
    expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
    await dialog.getByRole('button',{name:'Confirm',exact:true}).click();
    await expect(dialog).toBeHidden();
    const result=(await containers()).page;
    expect(result.total).toBe(2n);
    const oldItem=result.items.find(item=>item.target.assetId===old.assetId);
    const lifecycle=oldItem.fields.find(value=>value.name==='lifecycle')?.value.text;
    if(width===1440)expect(lifecycle).toBe('ASSET_LIFECYCLE_RETIRED');
    else expect(lifecycle).not.toBe('ASSET_LIFECYCLE_RETIRED');
    const current=result.items.filter(item=>item.fields.some(value=>value.name==='runtime_object_id'&&value.value.text==='b'.repeat(64)));
    expect(current).toHaveLength(1);
    expect((await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.WORKLOAD],limit:25})})).page.total).toBe(1n);
    await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
    await expect(page.getByRole('region',{name:'Resource details'}).getByRole('heading',{name:'worker-a',exact:true})).toBeVisible();
    await expect(page.getByRole('button',{name:'Changes to clarify',exact:true})).toHaveCount(0);
  });
});
