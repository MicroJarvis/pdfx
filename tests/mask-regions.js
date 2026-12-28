// Independently labelled in the unrotated original, in thousandths of a page.
// Include the whitespace around and between lines. The denominator must not
// depend on which paragraphs the current index or renderer decided to cover.
export const regions = {
  mixed: { text: [[60,45,850,215], [60,795,850,880]], protected: [[40/440*1000,145/560*1000,400/440*1000,415/560*1000]] },
  // Hand-labelled native raster rows of rules and adjacent email addresses.
  // Blitting these back through the same canvas scaler identifies their AA
  // fringes even when they share a fractional boundary with the text ROI.
  "1706.03762-1": {
    email270: [[95,257,525,268],[95,307,525,318],[220,346,400,357]],
    rules: [[104,595,255,597]], email: [[95,258,525,268],[95,308,525,318],[220,347,400,357]],
    text: [[300,180,700,215],[180,290,840,324],[180,353,840,387],[420,415,585,436],
      [165,480,835,740],[165,752,835,903]],
    markers: [[327,298],[492,298],[642,298],[807,298],[317,361],[523,361],[535,359],
      [746,361],[550,424],[562,422],[197,757],[197,869],[197,883]],
  },
  "1706.03762-3": { text: [[160,505,840,920]], protected: [[295,80,705,500]] },
  "1706.03762-4": { text: [[160,340,840,460],[160,524,840,575],[160,790,840,878]],
    protected: [[190,108,810,335],[340,580,840,628]] },
  "1706.03762-6": { text: [[160,265,840,407],[160,470,840,925]],
    protected: [[170,137,830,245],[350,412,650,470]] },
  "alexnet-1": { email: [[95,210,525,219]], text: [[170,130,830,188],[170,230,830,264],[160,300,840,933]] },
  "1409.0473-1": { rules: [[104,719,255,721]], text: [[160,95,840,250],[160,270,840,906],[190,911,355,930]],
    markers: [[437,223],[197,913]] },
  "1512.03385-1": { rules: [[45,692,150,694]], text: [[200,125,780,230],[70,275,480,869],[90,877,480,901],[495,384,900,907]],
    markers: [[274,612],[101,879]], protected: [[501,275,899,383]] },
  "1006.1024-1": { text: [[75,70,925,244],[70,320,498,927],[502,320,930,630]],
    protected: [[580,902,930,930]] },
};

// The separate 612 × 792 table fixture has four independent prose regions.
export const booktabs = {
  text: [[115,140,490,190],[515,140,890,190],[115,535,490,580],[515,535,890,580]],
  protected: [[120,235,880,505]],
};

export const ruledPages = {
  booktabs,
  tall: {
    text: [[115,140,490,190],[515,140,890,190],[115,635,490,680],[515,635,890,680]],
    protected: [[120,235,880,605]],
  },
  separators: {
    text: [[115,150,490,200],[515,150,890,200],[115,445,490,490],[515,445,890,490],
      [115,815,490,850],[515,815,890,850]],
    protected: [[120,40,880,120],[120,930,880,960]],
  },
};
