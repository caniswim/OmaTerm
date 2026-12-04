#include "keypress.h"
#include <cstdio>
int main() {
    for (uint kind=0;kind<10;++kind)
        for (float speed : {0.5f,240.f/260.f,1.f,2.f})
            for (uint tick=0;tick<=144;++tick) {
                float age=tick/144.f;
                auto e=keypressEntrance(kind,age,speed,12.5f,27.f);
                std::printf("%u %.9g %.9g %.9g %.9g %.9g %.9g %.9g %.9g %.9g %.9g\n",
                            kind,speed,age,e.alpha,e.offset.x,e.offset.y,e.scale.x,e.scale.y,e.anchor.x,e.anchor.y,e.warm);
            }
}
