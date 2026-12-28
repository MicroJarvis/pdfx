// Independent RGBA8 PNG oracle for the central 360 x 240 pt crop.
import { readFileSync, readdirSync } from "node:fs";
import { inflateSync } from "node:zlib";
import assert from "node:assert/strict";
const dir = process.argv[2];
const golden = [
  [[520,304],[1072,732]], [[896,280],[468,832]],
  [[920,656],[368,228]], [[544,680],[972,128]]
];
function paeth(a,b,c) {
  const x=Math.abs(b-c), y=Math.abs(a-c), z=Math.abs(a+b-2*c);
  return x<=y && x<=z ? a : y<=z ? b : c;
}
for (const file of readdirSync(dir)) {
  const angle = Number(file.split("-")[2].split(".")[0]);
  const png = readFileSync(dir+"/"+file), chunks=[];
  for (let i=8;i<png.length;) {
    const n=png.readUInt32BE(i);
    if (png.toString("ascii",i+4,i+8)==="IDAT") chunks.push(png.subarray(i+8,i+8+n));
    i+=12+n;
  }
  const data=inflateSync(Buffer.concat(chunks)), w=1440*4, line=w+1;
  assert.equal(data.length,960*line);
  for(let i=0;i<data.length;i+=line) {
    const filter=data[i];
    assert.ok(filter<=4);
    for(let j=i+1;j<i+line;j++) {
      const a=j-i>4?data[j-4]:0, b=i?data[j-line]:0, c=i&&j-i>4?data[j-line-4]:0;
      data[j]+=filter===0?0:filter===1?a:filter===2?b:filter===3?(a+b)>>1:paeth(a,b,c);
    }
  }
  golden[angle/90].forEach(([x,y],k)=>{
    const index=y*line+1+x*4;
    assert.equal(data.toString("hex",index,index+4),k?"0000ffff":"ff0000ff",file);
  });
}
