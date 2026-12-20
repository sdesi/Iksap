// One transparent overlay for the hovered property. Use MuPDF's device matrices
// so nested forms, rotation, clipping and the current layer visibility all apply.
var doc = Document.openDocument(scriptArgs[0]), bits = scriptArgs[2];
for (var i = 0; i < bits.length; i++) doc.setLayerVisible(i, bits[i] === '1');
var page = doc.loadPage(+scriptArgs[1]), box = page.getBounds();
var w = box[2]-box[0], h = box[3]-box[1], scale = 1800 / Math.max(w,h);
var kind = scriptArgs[4], limit = +scriptArgs[5];
var rgb = ColorSpace.DeviceRGB, red = [1,0.02,0.18], white = [1,1,1];
var pix = new Pixmap(rgb,[0,0,Math.ceil(w*scale),Math.ceil(h*scale)],true);
pix.clear();
var draw = new DrawDevice(Matrix.identity,pix), device = {}, groups = [false], clips = [], masks = 0;
var maskDepth = 0, unit = new Path(); unit.rect(0,0,1,1);
function norm(a,b) { return Math.sqrt(a*a+b*b); }
function stretch(m) { return (norm(m[0]+m[3],m[1]-m[2])+norm(m[0]-m[3],m[1]+m[2]))/2; }
function stroke(path,m) {
    var zoom = stretch(m);
    if (!zoom) return;
    draw.strokePath(path,new StrokeState({lineWidth:9/zoom}),m,rgb,white,0.88);
    draw.strokePath(path,new StrokeState({lineWidth:5/zoom}),m,rgb,red,1);
}
function match(cs, color, alpha, params, text) {
    if (kind === 'alpha') return alpha < 1 || groups[groups.length-1] || masks > 0;
    if (kind === 'overprint') return params && params.overPrinting;
    if (kind === 'text') return text;
    if (!cs) return false;
    if (kind === 'rgb') return cs.isRGB();
    if (kind === 'spot') return cs.isDeviceN();
    if (!cs.isCMYK() || color.length !== 4) return false;
    var sum = color[0]+color[1]+color[2]+color[3];
    if (kind === 'white') return params && params.overPrinting && sum === 0;
    if (kind === 'rich') return text && color[3] >= 1 && sum > 1;
    if (kind === 'ink') return limit > 300000 ? sum > 3.000001 : Math.abs(sum*100000-limit) < 1;
    return false;
}
function paint(name, index, text) {
    device[name] = function() {
        if (maskDepth) return draw[name].apply(draw,arguments);
        var a = arguments, m = a[index-1], obj = a[0];
        if ((kind === 'line' || kind === 'thin') && name === 'strokePath') {
            var mm = a[1].getLineWidth()*stretch(m)/scale*25.4/72;
            if (kind === 'thin' ? mm < 0.1-1e-7 : Math.abs(mm*100000-limit)<1) stroke(obj,m);
            return;
        }
        if (kind === 'fonts' && text) {
            var missing = new Text(), any = false;
            obj.walk({showGlyph:function(font,trm,glyph,unicode,vertical) {
                if (fonts.indexOf(font.getName()) < 0) return;
                missing.showGlyph(font,trm,glyph,unicode,!!vertical);
                any = true;
            }});
            if (!any) return;
            obj = missing;
        } else if (!match(a[index],a[index+1],a[index+2],a[index+3],text)) return;
        if (text) {
            draw.strokeText(obj,new StrokeState({lineWidth:4/Math.max(0.001,stretch(m))}),m,rgb,white,0.85);
            draw.fillText(obj,m,rgb,red,1);
        } else if (name === 'fillPath') {
            draw.fillPath(obj,a[1],m,rgb,red,0.46);
            stroke(obj,m);
        } else stroke(obj,m);
    };
}
paint('fillPath',3,false); paint('strokePath',3,false);
paint('fillText',2,true); paint('strokeText',3,true);
function image(img,m,cs,ink,alpha,params) {
    var low = Math.min(72*scale*img.getWidth()/norm(m[0],m[1]),72*scale*img.getHeight()/norm(m[2],m[3]));
    if (kind !== 'images' && !(kind === 'low' && Math.round(low)<limit)
        && !(kind === 'alpha' && img.getMask()) && !match(cs,ink,alpha,params,false)) return;
    draw.fillPath(unit,false,m,rgb,red,0.38);
    stroke(unit,m);
}
device.fillImage = function(img,m,a,p) {
    if (maskDepth) return draw.fillImage.apply(draw,arguments);
    image(img,m,img.getColorSpace(),[],a,p);
};
device.fillImageMask = function() {
    if (maskDepth) return draw.fillImageMask.apply(draw,arguments);
    image.apply(null,arguments);
};
device.fillShade = function(){ if (maskDepth) draw.fillShade.apply(draw,arguments); };
device.beginGroup = function(bounds,cs,isolated,knockout,blend,alpha) {
    groups.push(groups[groups.length-1] || alpha < 1 || blend !== 'Normal');
};
device.endGroup = function(){ groups.pop(); };
device.beginMask = function(){ draw.beginMask.apply(draw,arguments); maskDepth++; };
device.endMask = function(){ maskDepth--; draw.endMask(); clips.push(true); masks++; };
['clipPath','clipStrokePath','clipText','clipStrokeText','clipImageMask'].forEach(function(n) {
    device[n] = function(){ draw[n].apply(draw,arguments); clips.push(false); };
});
device.popClip = function(){ if (clips.pop()) masks--; draw.popClip(); };
page.run(device,[scale,0,0,scale,-box[0]*scale,-box[1]*scale]);
draw.close();
pix.saveAsPNG(scriptArgs[3]);
